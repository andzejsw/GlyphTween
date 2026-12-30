// File access belongs to the host. Never treat a model action as a shell command.
import { open, writeFile } from 'node:fs/promises';
import { availableParallelism } from 'node:os';

// Leave room for the tool name, JSON-RPC envelope, request ID and client metadata.
const payload = 16 * 1024 * 1024 - 1024;
const memory = 64 * 1024 * 1024;

// Prefetch small files in parallel. Defer large files to the packing loop
// so concurrent reads cannot multiply the input budget.
const width = availableParallelism();
async function source(path, max = payload) {
  const file = await open(path);
  try {
    const {size} = await file.stat();
    if (size > payload) throw new Error('FILE_TOO_LARGE');
    if (size > max) return null;
    const data = Buffer.allocUnsafe(size);
    for (let offset = 0; offset < size;) {
      const {bytesRead} = await file.read(data, offset, size - offset);
      if (!bytesRead) throw new Error('Source changed during export');
      offset += bytesRead;
    }
    return data.toString('utf8');
  } finally {
    await file.close();
  }
}

async function prefetch(jobs, cache) {
  const reads = [];
  for (const {files} of jobs) {
    if (files?.size !== 2) continue;
    for (const path of files.values()) {
      if (cache.has(path)) continue;
      const task = source(path, payload / (2 * width));
      cache.set(path, task);
      reads.push(task);
    }
  }
  // readPair reports individual failures to the affected jobs.
  await Promise.allSettled(reads);
}

export async function readPair(files, cache = new Map()) {
  if (files.size !== 2) throw new Error('Expected two approved files');
  return new Map(await Promise.all(Array.from(files, async ([name, path]) => {
    const pending = cache.get(path);
    if (!pending || (await pending === null && pending === cache.get(path)))
      cache.set(path, source(path));
    return [name, await cache.get(path)];
  })));
}

function icon(inputs, args) {
  if (typeof args === 'string') {
    const [action, ...parts] = args.trim().split(/\s+/);
    if (action !== 'avd') throw new Error('Expected avd');
    if (/^\d+$/.test(parts[2])) parts[2] = Number(parts[2]);
    args = parts;
  }
  if (!Array.isArray(args) || args.length < 2 || args.length > 4)
    throw new Error('Expected [from, to, milliseconds?, easing?]');
  const [from, to, ...timing] = args;
  if (!inputs.has(from) || !inputs.has(to)) throw new Error('Unknown artwork');
  return { avd: [inputs.get(from), inputs.get(to), ...timing] };
}

async function call(client, args) {
  const reply = await client.callTool({ name: 'glyphtween', arguments: args });
  const result = JSON.parse(reply.content[0].text);
  if (reply.isError) throw Object.assign(new Error(result.hint || 'Tool failed'), { code: result.code });
  return result;
}

export async function androidIcon(client, inputs, args) {
  const result = await call(client, icon(inputs, args));
  if (!result.ok || !result.xml) throw new Error(result.hint || 'No XML returned');
  return result;
}

const failure = e => ({ ok: false, error: e.code || e.message });

async function save(output, result) {
  if (!result.ok || result.stage) return { ...result, ok: false };
  if (!result.xml) throw new Error('No XML returned');
  const warnings = result.warnings ?? result.validation?.warnings ?? [];
  try {
    await writeFile(output, result.xml, { flag: 'wx' });
    return { ok: true, file: output, warnings };
  } catch (e) {
    return { ...failure(e), warnings };
  }
}

// Only retry size failures before saving any file. Successful exports and
// individual tool errors retain their original positions when a group splits.
async function submit(client, group, results) {
  const requests = group.map(item => item.request);
  let rows;
  try {
    const reply = await call(client, requests.length === 1 ? requests[0] : {jobs: requests});
    rows = requests.length === 1 ? [reply] : reply.results;
    if (!Array.isArray(rows) || rows.length !== requests.length)
      throw new Error('Missing icon results');
  } catch (e) {
    const oversized = e.code === 'BATCH_TOO_LARGE' ||
      (e.code === -32600 && /request exceeds|estimated JSON memory/i.test(e.message));
    if (group.length > 1 && oversized) {
      const mid = Math.floor(group.length / 2);
      await submit(client, group.slice(0, mid), results);
      return submit(client, group.slice(mid), results);
    }
    for (const {index} of group) results[index] = failure(e);
    return;
  }
  // Limit open file handles independently of the size of the RPC.
  let next = 0;
  async function write() {
    while (next < group.length) {
      const i = next++, {index, output} = group[i];
      try {
        results[index] = await save(output, rows[i]);
      } catch (e) {
        results[index] = failure(e);
      }
    }
  }
  await Promise.all(Array.from({length: Math.min(group.length, width)}, write));
}

export async function exportIcons(client, jobs, actions) {
  if (!Array.isArray(actions) || !jobs.length || actions.length !== jobs.length)
    throw new Error('Expected one action per approved job');
  const cache = new Map(), results = [];
  let group = [], bytes = 0, used = 0;
  for (const [index, {files, output}] of jobs.entries()) {
    if (index % width === 0) await prefetch(jobs.slice(index, index + width), cache);
    try {
      const inputs = await readPair(files, cache);
      const request = icon(inputs, actions[index]);
      // Count escaped UTF-8 bytes and a separator. Budget for decoded source
      // strings, the encoded request, and the server's object and array slots.
      const size = Buffer.byteLength(JSON.stringify(request)) + 1;
      const cost = size + 1280 + [...inputs.values()].reduce((n, s) => n + 2 * s.length, 0);
      if (size > payload || cost > memory) throw new Error('REQUEST_TOO_LARGE');
      if (bytes + size > payload || used + cost > memory) {
        cache.clear();
        await submit(client, group, results);
        group = [];
        bytes = used = 0;
      }
      group.push({index, output, request});
      bytes += size;
      used += cost;
    } catch (e) {
      cache.clear();
      results[index] = failure(e);
    }
  }
  if (group.length) await submit(client, group, results);
  return results;
}

// Register only this descriptor when the host already owns the file pairs.
export function androidTool(client, jobs) {
  const tool = {
    name: 'android_icons',
    description: 'Save all approved icons in order. One action per icon: avd FROM.svg TO.svg MS EASING. Defaults 300 linear.',
    inputSchema: { type: 'object', additionalProperties: false, required: ['actions'],
      properties: { actions: { type: 'array', items: { type: 'string' },
        minItems: jobs.length, maxItems: jobs.length } } }
  };
  return { tool, run: ({actions}) => exportIcons(client, jobs, actions) };
}

// A successful edit advances the revision even if the host cannot save the file.
export async function editIcon(client, ref, ops, output) {
  const result = await call(client, { command: 'pipeline', ref, ops, format: 'avd' });
  if (!result.ok || !result.valid || !result.compatible) return { ...result, ok: false };
  return { ...await save(output, result), ref: [result.project_id, result.revision] };
}
