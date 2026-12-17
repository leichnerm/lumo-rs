import assert from "node:assert/strict";
import test from "node:test";
import { inspectorSection, pageFromHash, pages } from "../src/navigation.ts";

test("the navigation resolves each shared page and defaults to Live", () => {
  for (const page of pages) assert.equal(pageFromHash(`#${page.toLowerCase()}`), page);
  assert.equal(pageFromHash(""), "Live");
  assert.equal(pageFromHash("#missing"), "Live");
});

test("Inspector links restore the requested section and reject unknown routes", () => {
  for (const [hash, section] of [["#inspector", "Performance"], ["#inspector/frames", "Frames"], ["#inspector/scene", "Scene"]]) {
    assert.equal(pageFromHash(hash), "Inspector");
    assert.equal(inspectorSection(hash), section);
  }
  assert.equal(pageFromHash("#inspector/unknown"), "Live");
});
