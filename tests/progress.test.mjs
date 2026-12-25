// `npm test` (Node 22.18 ou plus récent : il lit le TypeScript sans compilation).
import assert from "node:assert/strict";
import test from "node:test";
import { nextProgress, percent } from "../src/progress.ts";

const ev = (phase, done = 0, total = 0) => ({ romId: 1, phase, done, total });
const play = (...events) => events.reduce((prev, e) => nextProgress(prev, e), undefined);

test("émulateur absent : quatre étapes, sans retour en arrière", () => {
  const steps = [];
  ["prepare", "download", "extract", "finalize", "download", "decrypt", "finalize"].reduce((prev, phase) => {
    const next = nextProgress(prev, ev(phase));
    steps.push(next.step);
    return next;
  }, undefined);
  assert.deepEqual(steps, [1, 1, 2, 2, 3, 4, 4]);
});

test("pause : la barre et l'étape restent, puis reprennent", () => {
  const paused = play(ev("download", 40, 100), ev("paused", 1, 1), ev("paused", 2, 2));
  assert.equal(percent(paused), 40);
  assert.equal(paused.step, 1);
  assert.equal(nextProgress(paused, ev("download", 41, 100)).step, 1);
});

test("dans la file sans avoir commencé : pas de barre", () => {
  assert.equal(percent(play(ev("prepare"), ev("queued", 3, 4))), null);
});
