// Exercise the exact adapter emitted by the release binary, using real stdio.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm, truncate, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';

const bin = resolve(process.argv[2]);
const source = execFileSync(bin, ['spec', 'android-client']);
const { androidTool, editIcon, exportIcons } =
  await import('data:text/javascript;base64,' + source.toString('base64'));

async function session(mode, check) {
  const child = spawn(bin, ['mcp', mode], {stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true});
  const exit = once(child, 'close');
  const lines = createInterface({input: child.stdout})[Symbol.asyncIterator]();
  let id = 0;
  async function rpc(method, params) {
    child.stdin.write(JSON.stringify({jsonrpc:'2.0', id:++id, method, params}) + '\n');
    const reply = JSON.parse((await lines.next()).value);
    assert.equal(reply.id, id);
    assert.ok(reply.result);
    return reply.result;
  }
  try {
    await rpc('initialize', {protocolVersion:'2025-11-25'});
    child.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
    const {tools} = await rpc('tools/list', {});
    const schema = tools[0].inputSchema.properties.jobs;
    assert.equal(schema.minItems, 1);
    assert.equal(schema.maxItems, undefined);
    const calls = [];
    await check({callTool(params) {
      calls.push(params.arguments);
      return rpc('tools/call', params);
    }}, calls);
  } finally {
    child.stdin.end();
    assert.equal((await exit)[0], 0);
  }
}

const dir = await mkdtemp(join(tmpdir(), 'glyphtween-icons-'));
try {
  const from = await readFile('examples/play.svg', 'utf8');
  const to = await readFile('examples/pause.svg', 'utf8');
  // Exercise raw MCP independently of the adapter's file I/O scheduling.
  for (const mode of ['--icons', '--compact']) {
    await session(mode, async (client, calls) => {
      const jobs = Array.from({length: 100}, (_, i) => ({avd: [from, to, 200 + i]}));
      const reply = await client.callTool({name:'glyphtween', arguments:{jobs}});
      assert.equal(calls.length, 1);
      assert.equal(reply.isError, false);
      const batch = JSON.parse(reply.content[0].text);
      assert.equal(batch.version, 1);
      assert.equal(batch.ok, true);
      assert.equal(batch.results.length, jobs.length);
      batch.results.forEach((result, i) => {
        assert.equal(result.ok, true);
        assert.ok(result.xml.includes(`duration="${200 + i}"`));
      });
    });
  }
  const src = join(dir, 'approved.svg');
  await writeFile(src, from);
  const files = new Map([['play', src], ['pause', 'examples/pause.svg']]);
  const jobs = Array.from({length: 5}, (_, i) => ({files, output: join(dir, i + '.xml')}));
  const action = 'avd play pause 300 linear';
  // One agent action list, 100 different files, one real RPC and 100 saved AVDs.
  await session('--icons', async (client, calls) => {
    const many = [], actions = [];
    for (let i = 0; i < 100; i++) {
      const left = join(dir, 'a' + i + '.svg'), right = join(dir, 'b' + i + '.svg');
      const color = '#' + (0x123400 + i).toString(16);
      await writeFile(left, from.replace('#4f46e5', color));
      await writeFile(right, to.replace('#4f46e5', color));
      many.push({files: new Map([['play', left], ['pause', right]]),
        output: join(dir, 'icon-' + i + '.xml')});
      actions.push('avd play pause ' + (300 + i));
    }
    const reports = await androidTool(client, many).run({actions});
    assert.deepEqual(calls.map(c => c.jobs.length), [100]);
    assert.deepEqual(reports.map(r => r.file), many.map(j => j.output));
    for (const [i, report] of reports.entries()) {
      assert.ok(report.ok && !report.xml);
      const xml = await readFile(report.file, 'utf8');
      assert.ok(xml.includes(`duration="${300 + i}"`));
      assert.ok(xml.toLowerCase().includes((0x123400 + i).toString(16)));
    }
  });
  // Escapes and multibyte characters count towards the actual request size.
  await session('--compact', async (client, calls) => {
    const large = join(dir, 'large.svg');
    await writeFile(large, from + '<!--' + 'é"'.repeat(200000) + '-->');
    const files = new Map([['play', large], ['pause', 'examples/pause.svg']]);
    const big = Array.from({length: 24}, (_, i) => ({files, output: join(dir, 'big-' + i + '.xml')}));
    const reports = await exportIcons(client, big, big.map(() => action));
    assert.ok(reports.every(r => r.ok));
    assert.equal(calls.length, 2);
    for (const args of calls) assert.ok(Buffer.byteLength(JSON.stringify(args)) < 16 * 1024 * 1024);
    assert.equal(calls.flatMap(c => c.jobs).length, big.length);
  });
  // A combined output can exceed the server budget even when all inputs fit.
  await session('--icons', async (client, calls) => {
    const limited = {callTool: req => req.arguments.jobs?.length > 2
      ? {isError: true, content: [{text: '{"code":"BATCH_TOO_LARGE"}'}]}
      : client.callTool(req)};
    const split = jobs.map((job, i) => ({...job, output: join(dir, 'split-' + i + '.xml')}));
    const reports = await exportIcons(limited, split, split.map(() => action));
    assert.ok(reports.every(r => r.ok));
    assert.deepEqual(calls.map(c => c.jobs?.length ?? 1), [2, 1, 2]);
  });
  await session('--icons', async (client, calls) => {
    const huge = join(dir, 'huge.svg');
    await writeFile(huge, '');
    await truncate(huge, 16 * 1024 * 1024);
    const mixed = [src, huge, join(dir, 'missing.svg'), src].map((path, i) => ({
      files: new Map([['play', path], ['pause', 'examples/pause.svg']]),
      output: join(dir, 'mixed-' + i + '.xml')
    }));
    const reports = await exportIcons(client, mixed, mixed.map(() => action));
    assert.deepEqual(reports.map(r => r.error ?? r.ok), [true, 'FILE_TOO_LARGE', 'ENOENT', true]);
    assert.deepEqual(calls.map(c => c.jobs.length), [2]);
  });
  await session('--icons', async (client, calls) => {
    const {tool, run} = androidTool(client, jobs);
    assert.equal(tool.inputSchema.properties.actions.maxItems, 5);
    await assert.rejects(run({actions: []}));
    const reports = await run({actions: [action, 'avd play pause 0', action, action, action]});
    assert.deepEqual(calls.map(c => c.jobs.length), [5]);
    assert.deepEqual(reports.map(r => r.ok), [true, false, true, true, true]);
    assert.ok(reports[1].code);
    assert.ok(reports.every(r => !r.xml));
    const original = await readFile(jobs[0].output, 'utf8');
    assert.match(original, /duration="300"/);
    await assert.rejects(readFile(jobs[1].output), {code:'ENOENT'});
    const again = await exportIcons(client, jobs.slice(0, 3), [action, 'avd ../play pause', 'bash play pause']);
    assert.equal(again[0].error, 'EEXIST');
    assert.ok(again.every(r => !r.ok));
    assert.equal(await readFile(jobs[0].output, 'utf8'), original);
    const changed = from.replace('M6 4', 'M7 4');
    await writeFile(src, changed);
    const updated = await exportIcons(client, [jobs[1]], [['play', 'pause']]);
    assert.ok(updated[0].ok);
    assert.equal(calls.at(-1).avd[0], changed);
  });
  await session('--compact', async (client, calls) => {
    const reply = await client.callTool({name:'glyphtween', arguments:{pair:[from,to],remember:true}});
    const {project_id,revision} = JSON.parse(reply.content[0].text);
    const ref = [project_id,revision], ops = [{op:'scale_time',factor:2}];
    const file = join(dir, 'edited.xml');
    const edited = await editIcon(client, ref, ops, file);
    assert.equal(calls.length, 2);
    assert.deepEqual(edited.ref, [project_id,2]);
    assert.match(await readFile(file, 'utf8'), /duration="600"/);
    await assert.rejects(editIcon(client, ref, ops, file), {code:'STALE_REVISION'});
    const blocked = await editIcon(client, edited.ref, ops, file);
    assert.equal(blocked.error, 'EEXIST');
    assert.deepEqual(blocked.ref, [project_id,3]);
  });
} finally {
  await rm(dir, {recursive:true, force:true});
}
