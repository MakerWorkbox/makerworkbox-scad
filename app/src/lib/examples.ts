import type { FileData } from '../host/types.ts';

import catalog from '../../examples/catalog.json';
import cc0 from '../../examples/COPYING-CC0.txt?raw';
import { encode } from './files.ts';

const pictures = import.meta.glob<string>('../../examples/previews/*.png', { query: '?url', import: 'default', eager: true });
export const preview = (example: Example) => pictures[`../../examples/previews/${example.file.slice(0, -5)}.png`]!;
export const origin = (example: Example) =>
  ['parts-box.scad', 'fillets.scad', 'sketch.scad'].includes(example.file) ? 'Maker Workbox SCAD' : 'OpenSCAD';

const urls = import.meta.glob<string>('../../examples/files/*', { query: '?url', import: 'default', eager: true });
const url = (name: string) => urls[`../../examples/files/${name}`]!;

export interface Example {
  file: string;
  title: string;
  group: string;
  /** Files that the example needs besides its own. */
  extra?: string[];
}

/** Keep the web and native browsers on the same catalog. See docs/licences.md. */
export const examples: Example[] = catalog;
export const starter: Example = examples[0]!;

export async function loadExample(example: Example, withPreview = false): Promise<FileData> {
  const load = async (name: string): Promise<[string, Uint8Array]> => {
    const response = await fetch(url(name));
    if (!response.ok) throw Error(`Could not load the example (HTTP ${response.status}).`);
    return [name, new Uint8Array(await response.arrayBuffer())];
  };
  const files = await Promise.all([example.file, ...(example.extra ?? [])].map(load));
  if (withPreview) {
    const image = await fetch(preview(example));
    if (!image.ok) throw Error('Could not load the project preview.');
    const source =
      origin(example) === 'OpenSCAD'
        ? 'https://github.com/openscad/openscad/tree/master/examples'
        : 'https://github.com/MakerWorkbox/makerworkbox-scad/tree/main/app/examples';
    const notice = [
      example.title,
      'Example source and companion files: ' + origin(example),
      source,
      'Files: ' + files.map(([name]) => name).join(', '),
      'CC0 1.0 Universal. Original notices are preserved in the source files.',
      'preview.png was rendered from this example with Maker Workbox SCAD.',
      '',
      cc0,
    ].join('\n');
    files.push(['preview.png', new Uint8Array(await image.arrayBuffer())], ['LICENSE.txt', encode(notice)]);
  }
  return Object.fromEntries(files);
}
