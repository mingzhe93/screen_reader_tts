#!/usr/bin/env node

// Checks the "this chat is getting long" rule (src/assistant-context.ts): the notice appears
// once the conversation takes 80% of the context length, not before, never from a count made
// under another context length, and a stopped turn keeps the earlier count.
//
// Run with: npm run test:assistant-context

import assert from 'node:assert/strict';
import os from 'os';
import path from 'path';
import { fileURLToPath, pathToFileURL } from 'url';
import { build } from 'esbuild';

const here = path.dirname(fileURLToPath(import.meta.url));
const bundle = path.join(os.tmpdir(), `voicereader-assistant-context-${process.pid}.mjs`);
await build({
  entryPoints: [path.join(here, '..', 'src', 'assistant-context.ts')],
  bundle: true,
  format: 'esm',
  platform: 'node',
  outfile: bundle,
  logLevel: 'silent',
});
const { CONTEXT_WARN_SHARE, contextShare, contextWarning, nextContextUse } = await import(pathToFileURL(bundle).href);

let passed = 0;
function check(name, fn) {
  try {
    fn();
    passed += 1;
  } catch (error) {
    console.error(`FAIL ${name}\n${error.stack ?? error}`);
    process.exitCode = 1;
  }
}

check('the threshold is 80%', () => assert.equal(CONTEXT_WARN_SHARE, 0.8));

check('no notice below 80%, a notice from 80%', () => {
  assert.equal(contextWarning({ tokens: 7999, ctx_size: 10000 }, 'chat'), null);
  assert.ok(contextWarning({ tokens: 8000, ctx_size: 10000 }, 'chat'));
  // 32,000 tokens of context: the notice starts at 25,600.
  assert.equal(contextWarning({ tokens: 25599, ctx_size: 32000 }, 'chat'), null);
  assert.ok(contextWarning({ tokens: 25600, ctx_size: 32000 }, 'chat'));
});

check('the notice names the share and asks for a new chat', () => {
  const text = contextWarning({ tokens: 8200, ctx_size: 10000 }, 'chat');
  assert.match(text, /^This chat is getting long \(82% full\)\./);
  assert.match(text, /start a new chat/);
  assert.match(text, /less accurate/);
  assert.match(contextWarning({ tokens: 9000, ctx_size: 10000 }, 'conversation'), /^This conversation is getting long \(90% full\)/);
});

check('a full or over-full window reads 100%, not more', () => {
  assert.match(contextWarning({ tokens: 12000, ctx_size: 10000 }, 'chat'), /\(100% full\)/);
});

check('a count made under another context length does not apply', () => {
  const use = { tokens: 9000, ctx_size: 10000 };
  assert.ok(contextWarning(use, 'chat', 10000));
  assert.equal(contextWarning(use, 'chat', 32768), null, 'the model was reloaded with a larger window');
  assert.equal(contextShare(use, 32768), null);
  assert.ok(contextWarning(use, 'chat', null), 'an unknown server length does not hide it');
});

check('missing or malformed counts give no notice', () => {
  for (const use of [null, undefined, {}, { tokens: NaN, ctx_size: 100 }, { tokens: 10, ctx_size: 0 }, { tokens: -1, ctx_size: 100 }, { tokens: Infinity, ctx_size: 100 }]) {
    assert.equal(contextShare(use), null);
    assert.equal(contextWarning(use, 'chat'), null);
  }
});

check('a turn without a count keeps the earlier one; a valid count replaces it', () => {
  const earlier = { tokens: 100, ctx_size: 1000 };
  assert.equal(nextContextUse(earlier, {}), earlier, 'a stopped turn');
  assert.equal(nextContextUse(earlier, { context: null }), earlier);
  assert.equal(nextContextUse(earlier, { context: { tokens: NaN, ctx_size: 1000 } }), earlier);
  const later = { tokens: 900, ctx_size: 1000 };
  assert.equal(nextContextUse(earlier, { context: later }), later);
  assert.equal(nextContextUse(null, { context: later }), later);
  assert.equal(nextContextUse(null, {}), null);
});

console.log(`assistant context: ${passed} checks passed`);
