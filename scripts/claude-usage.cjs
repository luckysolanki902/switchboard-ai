#!/usr/bin/env node
// Optional, silent Claude Code status-line consumer. Never persist the input.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { homedir } = require('node:os');
const { randomUUID } = require('node:crypto');
const { isDeepStrictEqual } = require('node:util');

function snapshot(input, observed_at) {
  const rate_limits = {};
  for (const [key, seconds] of [['five_hour', 18000], ['seven_day', 604800]]) {
    const { used_percentage, resets_at } = input?.rate_limits?.[key] ?? {};
    if (Number.isFinite(used_percentage) && used_percentage >= 0 && used_percentage <= 100 &&
        Number.isSafeInteger(resets_at) && resets_at > observed_at && resets_at - observed_at <= seconds) {
      rate_limits[key] = { used_percentage, resets_at };
    }
  }
  return Object.keys(rate_limits).length ? { observed_at, rate_limits } : null;
}

function save(dir, data) {
  if (!path.isAbsolute(dir) || !fs.lstatSync(dir).isDirectory()) throw new Error();
  const target = path.join(dir, 'switchboard-usage.json');
  const prev = fs.lstatSync(target, { throwIfNoEntry: false });
  if (prev) {
    if (!prev.isFile() || prev.nlink !== 1 || prev.size > 4096 ||
        (process.getuid && (prev.uid !== process.getuid() || (prev.mode & 0o777) !== 0o600))) throw new Error();
    const saved = JSON.parse(fs.readFileSync(target, { flag: fs.constants.O_RDONLY | fs.constants.O_NOFOLLOW }));
    if (!Number.isSafeInteger(saved?.observed_at) || saved.observed_at <= 0 ||
        !isDeepStrictEqual(saved, snapshot(saved, saved.observed_at))) throw new Error();
    if (saved.observed_at > data.observed_at) return;
  }
  const temp = path.join(dir, '.switchboard-usage-' + randomUUID());
  const fd = fs.openSync(temp, 'wx', 0o600);
  try {
    try {
      fs.writeFileSync(fd, JSON.stringify(data) + '\n');
    } finally {
      fs.closeSync(fd);
    }
    if (!prev) {
      fs.linkSync(temp, target); // Create only if the destination is still absent.
    } else {
      const current = fs.lstatSync(target);
      if (current.ino !== prev.ino || current.ctimeMs !== prev.ctimeMs) return;
      fs.renameSync(temp, target);
    }
  } finally {
    fs.rmSync(temp, { force: true });
  }
}

async function main() {
  const chunks = [];
  let length = 0;
  for await (const chunk of process.stdin) {
    length += chunk.length;
    if (length <= 1024 * 1024) chunks.push(chunk);
  }
  if (length > 1024 * 1024) throw new Error();
  const args = process.argv.slice(2);
  if (args.length && (args.length !== 2 || args[0] !== '--dir' || !args[1])) throw new Error();
  const data = snapshot(JSON.parse(Buffer.concat(chunks).toString('utf8')), Math.floor(Date.now() / 1000));
  if (data) save(args[1] || process.env.CLAUDE_CONFIG_DIR || path.join(homedir(), '.claude'), data);
}

main().catch(() => { process.exitCode = 1; });
