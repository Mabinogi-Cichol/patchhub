//! Decode 7z blocks sequentially, using the shared archive plan and writer.
use super::{
    archive_recipe::{self, ArchiveWriter, Member, RawMember},
    invalid, Result,
};
use sevenz_rust2::{ArchiveEntry, ArchiveReader, EncoderMethod, Error, Password};
use std::{fs::File, io, path::Path, sync::atomic::AtomicBool};

pub(crate) type Archive = ArchiveReader<File>;

fn decode_error(error: Error) -> io::Error {
    match error {
        Error::PasswordRequired => invalid("sevenz_encrypted_unsupported"),
        Error::UnsupportedCompressionMethod(method) if method == "AES256_SHA256" => {
            invalid("sevenz_encrypted_unsupported")
        }
        _ => invalid("invalid_7z"),
    }
}

pub(crate) fn open(path: &Path) -> Result<Archive> {
    let mut file = File::open(path)?;
    let password = Password::empty();
    let mut metadata = sevenz_rust2::Archive::read(&mut file, &password).map_err(decode_error)?;
    if metadata
        .blocks
        .iter()
        .flat_map(|block| &block.coders)
        .any(|coder| coder.encoder_method_id() == EncoderMethod::ID_AES256_SHA256)
    {
        return Err(invalid("sevenz_encrypted_unsupported"));
    }

    // The 0.23 block walker counts streams, so keep streamless entries outside
    // its block slices. They are visited by the second loop of for_each_entries.
    let mut entries = Vec::with_capacity(metadata.files.len());
    let mut empty = Vec::new();
    let stream_map = &mut metadata.stream_map;
    let mut blocks = Vec::with_capacity(stream_map.file_block_index.len());
    let mut offsets = Vec::with_capacity(stream_map.file_block_index.len());
    for (entry, block) in metadata.files.into_iter().zip(&stream_map.file_block_index) {
        offsets.push(entries.len());
        if entry.has_stream() {
            entries.push(entry);
            blocks.push(*block);
        } else {
            empty.push(entry);
        }
    }
    offsets.push(entries.len());
    for start in &mut stream_map.block_first_file_index {
        *start = offsets[*start];
    }
    entries.append(&mut empty);
    blocks.resize(entries.len(), None);
    stream_map.file_block_index = blocks;
    metadata.files = entries;
    let mut archive = ArchiveReader::from_archive(metadata, file, password);
    archive.set_thread_count(1);
    Ok(archive)
}

pub(crate) fn plan(archive: &Archive, root: &Path, cancel: &AtomicBool) -> Result<Vec<Member>> {
    let entries = archive
        .archive()
        .files
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            if entry.is_anti_item() {
                return Err(invalid("invalid_7z"));
            }
            let attributes = entry.windows_attributes();
            let mode = (attributes >> 16) & 0o170000;
            let directory = entry.is_directory();
            if attributes & 0x400 != 0
                || (mode != 0 && mode != if directory { 0o040000 } else { 0o100000 })
            {
                return Err(invalid("sevenz_link_or_special_file"));
            }
            if directory && entry.has_stream() {
                return Err(invalid("invalid_7z"));
            }
            Ok(RawMember {
                index,
                source: entry.name().into(),
                directory,
                size: entry.size(),
            })
        });
    archive_recipe::plan_members(entries, root, cancel)
}

pub(crate) fn extract(
    archive: &mut Archive,
    members: &[Member],
    targets: &[crate::install::DirectTarget],
    cancel: &AtomicBool,
    wrote: &mut bool,
) -> Result<Vec<(String, String)>> {
    let mut writer = ArchiveWriter::new(targets, cancel, wrote, "sevenz");
    let mut index = 0;
    let mut members = members.iter();
    let mut next = members.next();
    archive_recipe::check_cancel(cancel)?;
    archive
        .for_each_entries(|entry: &ArchiveEntry, reader| {
            let current = index;
            index += 1;
            let result = (|| {
                archive_recipe::check_cancel(cancel)?;
                if let Some(member) = next.filter(|member| member.index == current) {
                    let input = DecodeReader(reader);
                    writer.write_member_to_target(member, input)?;
                    next = members.next();
                } else if !entry.is_directory() {
                    return Err(invalid("sevenz_member_plan_changed"));
                }
                Ok(())
            })();
            result
                .map(|()| true)
                .map_err(|error| Error::Io(error, "archive write".into()))
        })
        .map_err(|error| match error {
            Error::Io(error, context) if context == "archive write" => error,
            error => decode_error(error),
        })?;
    if next.is_some() {
        return Err(invalid("invalid_7z"));
    }
    writer.finish()
}

struct DecodeReader<'a>(&'a mut dyn io::Read);

impl io::Read for DecodeReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer).map_err(|_| invalid("invalid_7z"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{install::DirectTarget, operation};
    use sevenz_rust2::{encoder_options::AesEncoderOptions, ArchiveWriter, SourceReader};
    use std::{
        fs,
        io::Cursor,
        sync::{atomic::Ordering, Arc},
    };

    pub(crate) fn fixture(files: &[(&str, &[u8])], solid: bool) -> Vec<u8> {
        let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
        let (streams, empty): (Vec<_>, Vec<_>) =
            files.iter().partition(|(_, bytes)| !bytes.is_empty());
        if solid {
            let entries = streams
                .iter()
                .map(|(name, _)| ArchiveEntry::new_file(name))
                .collect();
            let readers = streams
                .iter()
                .map(|(_, bytes)| SourceReader::new(*bytes))
                .collect();
            writer.push_archive_entries(entries, readers).unwrap();
        } else {
            writer.set_content_methods(vec![EncoderMethod::COPY.into()]);
            for (name, bytes) in streams {
                writer
                    .push_archive_entry(ArchiveEntry::new_file(name), Some(bytes))
                    .unwrap();
            }
        }
        for (name, _) in empty {
            writer
                .push_archive_entry::<&[u8]>(ArchiveEntry::new_file(name), None)
                .unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn save(root: &Path, bytes: &[u8]) -> std::path::PathBuf {
        let path = root.join("patch.7z");
        fs::write(&path, bytes).unwrap();
        path
    }

    fn targets(root: &Path, members: &[Member]) -> Vec<DirectTarget> {
        members
            .iter()
            .map(|member| DirectTarget {
                path: member.destination.clone(),
                file: root.join(&member.destination),
            })
            .collect()
    }

    #[test]
    fn sevenz_solid_and_non_solid_extract_to_matching_game_directory() {
        let files: &[(&str, &[u8])] = &[
            ("outer/inner/data/text", b"translated"),
            ("outer/inner/data/image", b"image bytes"),
            ("outer/inner/data/empty", b""),
        ];
        for solid in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("game");
            fs::create_dir_all(root.join("data")).unwrap();
            let path = save(temp.path(), &fixture(files, solid));
            let mut archive = open(&path).unwrap();
            assert_eq!(archive.archive().is_solid, solid);
            let cancel = AtomicBool::new(false);
            let members = plan(&archive, &root, &cancel).unwrap();
            let targets = targets(&root, &members);
            let mut wrote = false;
            let hashes = extract(&mut archive, &members, &targets, &cancel, &mut wrote).unwrap();
            assert!(wrote);
            assert_eq!(hashes.len(), files.len());
            for (name, bytes) in files {
                assert_eq!(
                    fs::read(root.join(name.strip_prefix("outer/inner/").unwrap())).unwrap(),
                    *bytes
                );
            }
        }
    }

    #[test]
    fn sevenz_rejects_unsafe_paths_and_special_entries() {
        let temp = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let mut paths = vec!["../outside", "/absolute", "C:/drive", "dir\\..\\outside"];
        if cfg!(windows) {
            paths.push("dir/file:stream");
        }
        for name in paths {
            let path = save(temp.path(), &fixture(&[(name, b"data")], false));
            assert_eq!(
                plan(&open(&path).unwrap(), temp.path(), &cancel)
                    .unwrap_err()
                    .to_string(),
                "unsafe_relative_path"
            );
        }
        for (attributes, anti_item, expected) in [
            (
                0o120777 << 16 | 0x8000,
                false,
                "sevenz_link_or_special_file",
            ),
            (0x400, false, "sevenz_link_or_special_file"),
            (0, true, "invalid_7z"),
        ] {
            let mut entry = ArchiveEntry::new_file("special");
            entry.has_windows_attributes = attributes != 0;
            entry.windows_attributes = attributes;
            entry.is_anti_item = anti_item;
            let mut writer = ArchiveWriter::create(temp.path().join("patch.7z")).unwrap();
            writer
                .push_archive_entry(entry, (!anti_item).then_some(&b"target"[..]))
                .unwrap();
            drop(writer.finish().unwrap());
            let archive = open(&temp.path().join("patch.7z")).unwrap();
            assert_eq!(
                plan(&archive, temp.path(), &cancel)
                    .unwrap_err()
                    .to_string(),
                expected
            );
        }
    }

    #[test]
    fn sevenz_rejects_encrypted_data_and_encrypted_headers() {
        let temp = tempfile::tempdir().unwrap();
        for encrypted_header in [false, true] {
            let path = temp.path().join("encrypted.7z");
            let mut writer = ArchiveWriter::create(&path).unwrap();
            let mut options = AesEncoderOptions::new(Password::from("fixture password"));
            options.num_cycles_power = 1;
            writer.set_content_methods(vec![options.into()]);
            writer.set_encrypt_header(encrypted_header);
            writer
                .push_archive_entry(ArchiveEntry::new_file("file"), Some(&b"test"[..]))
                .unwrap();
            drop(writer.finish().unwrap());
            assert_eq!(
                open(&path).err().unwrap().to_string(),
                "sevenz_encrypted_unsupported"
            );
        }
    }

    #[test]
    fn sevenz_rejects_truncated_header_and_corrupt_payload() {
        let temp = tempfile::tempdir().unwrap();
        let mut bytes = fixture(&[("file", b"patch contents")], false);
        let path = save(temp.path(), &bytes[..bytes.len() - 1]);
        assert_eq!(open(&path).err().unwrap().to_string(), "invalid_7z");
        bytes[32] ^= 1;
        let path = save(temp.path(), &bytes);
        let cancel = AtomicBool::new(false);
        let mut archive = open(&path).unwrap();
        let members = plan(&archive, temp.path(), &cancel).unwrap();
        let targets = targets(temp.path(), &members);
        let error = extract(&mut archive, &members, &targets, &cancel, &mut false).unwrap_err();
        assert_eq!(error.to_string(), "invalid_7z");
    }

    #[test]
    fn sevenz_cancels_after_first_chunk_of_a_solid_archive() {
        let temp = tempfile::tempdir().unwrap();
        let payload = vec![42; 1024 * 1024];
        let path = save(
            temp.path(),
            &fixture(&[("first", &payload), ("second", b"next")], true),
        );
        let mut archive = open(&path).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let members = plan(&archive, temp.path(), &cancel).unwrap();
        let targets = targets(temp.path(), &members);
        let flag = Arc::clone(&cancel);
        let mut wrote = false;
        let result = operation::run(
            Arc::clone(&cancel),
            move |progress| {
                if progress.bytes_done > 0 {
                    flag.store(true, Ordering::Relaxed);
                }
            },
            || extract(&mut archive, &members, &targets, &cancel, &mut wrote),
        );
        assert_eq!(result.unwrap_err().to_string(), "cancelled");
        assert!(wrote);
        assert!(!targets[1].file.exists());
        assert!(fs::metadata(&targets[0].file).unwrap().len() < payload.len() as u64);
    }
}
