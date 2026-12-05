//! Shared handle-based inventory and post-order removal. Callers own scope and locks.
use super::{failure, native::Captured, overflow, Node};
use crate::installer::outcome::CleanupFailure;
use std::{
    ffi::{OsStr, OsString},
    io,
    path::PathBuf,
};

#[derive(Default)]
pub(crate) struct TreeWalk {
    pub(crate) bytes: u64,
    pub(crate) entries: u64,
    pub(crate) files: u64,
    pub(crate) deleted: u64,
    pub(crate) failures: Vec<CleanupFailure>,
    pub(crate) failure_count: u64,
}
impl TreeWalk {
    pub(crate) fn fail(&mut self, failure: CleanupFailure) {
        self.failure_count = self.failure_count.saturating_add(1);
        self.failures.push(failure);
    }

    /// Counts a visited entry; the running total is the only bounded arithmetic left.
    pub(crate) fn visit(&mut self) -> io::Result<()> {
        self.entries = self.entries.checked_add(1).ok_or_else(overflow)?;
        Ok(())
    }
    pub(crate) fn record(&mut self, bytes: u64) -> io::Result<()> {
        self.bytes = self.bytes.checked_add(bytes).ok_or_else(overflow)?;
        Ok(())
    }
    fn count_removed(&mut self, directory: bool) -> io::Result<()> {
        self.deleted = self.deleted.checked_add(1).ok_or_else(overflow)?;
        if !directory {
            self.files = self.files.checked_add(1).ok_or_else(overflow)?;
        }
        Ok(())
    }
}
/// Read-only inventory. Directories are walked depth-first with a local stack of
/// in-progress frames: each frame keeps one open directory handle plus its
/// enumeration cursor, so a directory's whole subtree is drained before its next
/// sibling is opened. Open handles therefore stay bounded by the current depth
/// (not by the number of sibling directories), and the OS thread stack is unused.
struct InspectFrame {
    node: Node,
    names: Vec<OsString>,
    index: usize,
    loaded: bool,
}
pub(crate) fn inspect_tree(
    root: Node,
    state: &mut TreeWalk,
    mut allow: impl FnMut(&Node, &OsStr, usize) -> io::Result<bool>,
) {
    let mut stack = vec![InspectFrame {
        node: root,
        names: Vec::new(),
        index: 0,
        loaded: false,
    }];
    while let Some(last) = stack.len().checked_sub(1) {
        if !stack[last].loaded {
            stack[last].loaded = true;
            match stack[last].node.names() {
                Ok(names) => stack[last].names = names,
                Err(e) => {
                    let frame = stack.pop().unwrap();
                    state.fail(failure(&frame.node.path, &e));
                    continue;
                }
            }
        }
        if stack[last].index >= stack[last].names.len() {
            stack.pop();
            continue;
        }
        let name = stack[last].names[stack[last].index].clone();
        stack[last].index += 1;
        let result = (|| -> io::Result<Option<Node>> {
            state.visit()?;
            if !allow(&stack[last].node, &name, last)? {
                return Ok(None);
            }
            let node = stack[last].node.child(&name, false)?;
            let meta = node.file.metadata()?;
            if meta.is_dir() {
                Ok(Some(node))
            } else {
                state.record(meta.len())?;
                state.files = state.files.checked_add(1).ok_or_else(overflow)?;
                Ok(None)
            }
        })();
        match result {
            Ok(Some(node)) => stack.push(InspectFrame {
                node,
                names: Vec::new(),
                index: 0,
                loaded: false,
            }),
            Ok(None) => {}
            Err(e) => {
                let path = stack[last].node.path.join(&name);
                state.fail(failure(&path, &e));
            }
        }
    }
}
pub(crate) fn inspect_open(
    node: Node,
    state: &mut TreeWalk,
    allow: impl FnMut(&Node, &OsStr, usize) -> io::Result<bool>,
) {
    match node.metadata() {
        Ok(meta) if meta.is_dir() => inspect_tree(node, state, allow),
        Ok(meta) => {
            if let Err(e) = state.record(meta.len()).and_then(|()| {
                state.files = state.files.checked_add(1).ok_or_else(overflow)?;
                Ok(())
            }) {
                state.fail(failure(node.path(), &e));
            }
        }
        Err(e) => state.fail(failure(node.path(), &e)),
    }
}

/// Keeps the allowlisted root pinned, including during interrupted deletion.
pub(crate) fn remove_children(
    root: &Node,
    backup: bool,
    state: &mut TreeWalk,
    mut allow: impl FnMut(&Node, &OsStr, usize) -> io::Result<bool>,
) {
    let names = match root.names() {
        Ok(names) => names,
        Err(e) => {
            state.fail(failure(root.path(), &e));
            return;
        }
    };
    for name in names {
        let node = match state.visit().and_then(|()| allow(root, &name, 0)) {
            Ok(false) => continue,
            Ok(true) => root.child(&name, true),
            Err(e) => {
                state.fail(failure(&root.path().join(&name), &e));
                continue;
            }
        };
        match node {
            Ok(node) => remove_open(node, root, &name, backup, state, &mut allow),
            Err(e) => state.fail(failure(&root.path().join(&name), &e)),
        }
    }
}

pub(crate) fn remove_open(
    node: Node,
    parent: &Node,
    name: &OsStr,
    backup: bool,
    state: &mut TreeWalk,
    mut allow: impl FnMut(&Node, &OsStr, usize) -> io::Result<bool>,
) {
    let result = (|| {
        let directory = node.metadata()?.is_dir();
        let removed = delete_subtree(node, parent, name, 0, backup, state, &mut allow)?;
        state.record(removed)?;
        state.count_removed(directory)
    })();
    if let Err(e) = result {
        state.fail(failure(&parent.path().join(name), &e));
    }
}

/// One directory level awaiting deletion. The `captured` handle is kept until the
/// level's children have been handled, so deletion proceeds post-order without
/// relying on the call stack for depth.
struct Frame {
    captured: Captured,
    name: OsString,
    report_path: PathBuf,
    depth: usize,
    directory: bool,
    names: Vec<OsString>,
    index: usize,
    loaded: bool,
}
/// Deletes `node` (and its subtree) with a local explicit stack. The removed bytes
/// of the entry itself are returned; failures below the entry are recorded on
/// `state`, while a failure of the entry's own platform step is returned.
fn delete_subtree(
    node: Node,
    parent: &Node,
    name: &OsStr,
    depth: usize,
    backup: bool,
    state: &mut TreeWalk,
    allow: &mut impl FnMut(&Node, &OsStr, usize) -> io::Result<bool>,
) -> io::Result<u64> {
    let captured = node.capture(parent, name, backup)?;
    let directory = match captured.is_dir() {
        Ok(directory) => directory,
        Err(e) => {
            captured.abort(parent, name);
            return Err(e);
        }
    };
    let mut stack = vec![Frame {
        captured,
        name: name.to_os_string(),
        report_path: parent.path.join(name),
        depth,
        directory,
        names: Vec::new(),
        index: 0,
        loaded: false,
    }];
    loop {
        let last = stack.len() - 1;
        if !stack[last].loaded {
            stack[last].loaded = true;
            if stack[last].directory {
                match stack[last].captured.names() {
                    Ok(names) => stack[last].names = names,
                    Err(e) => {
                        let frame = stack.pop().unwrap();
                        if let Some(below) = stack.last() {
                            let up = below.captured.parent_ref();
                            frame.captured.abort(up, &frame.name);
                            state.fail(failure(&frame.report_path, &e));
                            continue;
                        }
                        frame.captured.abort(parent, &frame.name);
                        return Err(e);
                    }
                }
            }
        }
        if stack[last].index < stack[last].names.len() {
            let child = stack[last].names[stack[last].index].clone();
            stack[last].index += 1;
            process_child(&mut stack, last, &child, backup, state, allow);
            continue;
        }
        let frame = stack.pop().unwrap();
        let Some(below) = stack.last() else {
            return frame.captured.finish(parent, &frame.name, frame.directory);
        };
        let up = below.captured.parent_ref();
        match frame.captured.finish(up, &frame.name, frame.directory) {
            Ok(removed) => {
                if let Err(e) = state
                    .record(removed)
                    .and_then(|()| state.count_removed(frame.directory))
                {
                    state.fail(failure(&frame.report_path, &e));
                }
            }
            Err(e) => state.fail(failure(&frame.report_path, &e)),
        }
    }
}
fn process_child(
    stack: &mut Vec<Frame>,
    parent_index: usize,
    name: &OsStr,
    backup: bool,
    state: &mut TreeWalk,
    allow: &mut impl FnMut(&Node, &OsStr, usize) -> io::Result<bool>,
) {
    let report = stack[parent_index].captured.parent_ref().path.join(name);
    let depth = stack[parent_index].depth + 1;
    let allowed = state
        .visit()
        .and_then(|()| allow(stack[parent_index].captured.parent_ref(), name, depth));
    match allowed {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => {
            state.fail(failure(&report, &e));
            return;
        }
    }
    let node = match stack[parent_index].captured.child(name, true) {
        Ok(node) => node,
        Err(e) => {
            state.fail(failure(&report, &e));
            return;
        }
    };
    let captured = match node.capture(stack[parent_index].captured.parent_ref(), name, backup) {
        Ok(captured) => captured,
        Err(e) => {
            state.fail(failure(&report, &e));
            return;
        }
    };
    let directory = match captured.is_dir() {
        Ok(directory) => directory,
        Err(e) => {
            captured.abort(stack[parent_index].captured.parent_ref(), name);
            state.fail(failure(&report, &e));
            return;
        }
    };
    if directory {
        stack.push(Frame {
            captured,
            name: name.to_os_string(),
            report_path: report,
            depth,
            directory,
            names: Vec::new(),
            index: 0,
            loaded: false,
        });
        return;
    }
    match captured.finish(stack[parent_index].captured.parent_ref(), name, false) {
        Ok(removed) => {
            if let Err(e) = state
                .record(removed)
                .and_then(|()| state.count_removed(false))
            {
                state.fail(failure(&report, &e));
            }
        }
        Err(e) => state.fail(failure(&report, &e)),
    }
}
