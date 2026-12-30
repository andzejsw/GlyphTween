// File access belongs to the host. Never treat a model action as a shell command.
import { readFile, writeFile } from 'node:fs/promises';

export async function readPair(files, cache = new Map()) {
  if (files.size !== 2) throw new Error('Expected two approved files');
  return new Map(await Promise.all(Array.from(files, async ([name, path]) => {
    if (!cache.has(path)) cache.set(path, readFile(path, 'utf8'));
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

// One snapshot per invocation. Limit concurrent I/O and each RPC to three icons.
export async function exportIcons(client, jobs, actions) {
  if (!Array.isArray(actions) || !jobs.length || actions.length !== jobs.length)
    throw new Error('Expected one action per approved job');
  const cache = new Map(), results = [];
  for (let i = 0; i < jobs.length; i += 3) {
    const group = await Promise.all(jobs.slice(i, i + 3).map(async ({files}, j) => {
      try {
        return icon(await readPair(files, cache), actions[i + j]);
      } catch (e) {
        results[i + j] = failure(e);
      }
    }));
    const requests = group.filter(Boolean);
    if (!requests.length) continue;
    try {
      const reply = await call(client, requests.length === 1 ? requests[0] : { jobs: requests });
      const rows = requests.length === 1 ? [reply] : reply.results;
      if (!Array.isArray(rows) || rows.length !== requests.length)
        throw new Error('Missing icon results');
      const byRequest = new Map(requests.map((request, n) => [request, rows[n]]));
      await Promise.all(group.map(async (request, j) => {
        if (!request) return;
        try {
          results[i + j] = await save(jobs[i + j].output, byRequest.get(request));
        } catch (e) {
          results[i + j] = failure(e);
        }
      }));
    } catch (e) {
      group.forEach((request, j) => { if (request) results[i + j] = failure(e); });
    }
  }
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
