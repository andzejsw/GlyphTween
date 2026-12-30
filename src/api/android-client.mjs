// Resolve only approved local files. The model supplies names, never paths.
import { readFile } from 'node:fs/promises';

export async function readPair(files) {
  if (files.size !== 2) throw new Error('Expected two approved files');
  return new Map(await Promise.all(Array.from(files, async ([name, path]) =>
    [name, await readFile(path, 'utf8')])));
}

// Accept an action string or an array of names and optional timing values.
// Inputs can be SVG strings from readPair or IDs from this compact session.
export async function androidIcon(client, inputs, args) {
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
  const reply = await client.callTool({
    name: 'glyphtween',
    arguments: { avd: [inputs.get(from), inputs.get(to), ...timing] }
  });
  const result = JSON.parse(reply.content[0].text);
  if (reply.isError || !result.ok || !result.xml)
    throw new Error(result.hint || result.code || 'No XML returned');
  return result;
}
