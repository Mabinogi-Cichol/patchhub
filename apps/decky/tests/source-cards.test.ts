import assert from "node:assert/strict";
import test from "node:test";
import { sourceCardSummary, sourceTaskTargets, sourceTaskTerminal, type SourceTaskSnapshot } from "../src/source-tasks.ts";

const updating: SourceTaskSnapshot = {
  task_id: "update-1", kind: "update_source", key: "patchmoe", state: "running", instances: [], appid: null,
  progress: { phase: "fetching", completed: 2, total: 4, running: true }, match_updates: [], result: null, error: null,
};

test("source card summary and task target ownership", () => {
  const s = sourceCardSummary({ role: "publisher", status: "source_refresh_failed" }, updating)!;
  assert.equal(s.warning, false); assert.match(s.text, /2\/4.*50%/);
  assert.deepEqual(sourceCardSummary({ role: "publisher", status: null }, { ...updating, state: "cancelling" }), { text: "正在取消更新…", warning: false });
  assert.deepEqual(sourceCardSummary({ role: "publisher", status: "source_offline_cached" }, { ...updating, state: "failed" }), { text: "最近更新失败", warning: true });
  assert.deepEqual(sourceCardSummary({ role: "fallback_indexer", status: "source_refresh_failed" }), { text: "最近补查失败", warning: true });
  assert.equal(sourceCardSummary({ role: "publisher", status: "source_refreshed" }, { ...updating, state: "completed" }), null);
  assert.equal(sourceCardSummary({ role: "publisher", status: null }), null);
  const task = { ...updating, kind: "match_games" as const };
  assert.deepEqual([sourceTaskTargets(task, "game", 1), sourceTaskTargets({ ...task, instances: ["other"] }, "game", 1), sourceTaskTargets({ ...task, instances: ["game"] }, "game", 1),
    sourceTaskTargets(updating, "game", 1), sourceTaskTargets({ ...updating, match_updates: [{ appid: 1, instance_id: "game", status: "incomplete", candidates: [], diagnostics: [] }] }, "game", 1)],
    [true, false, true, false, true]);
  for (const st of ["completed", "failed", "cancelled"] as const) assert.equal(sourceTaskTerminal(st), true);
});
