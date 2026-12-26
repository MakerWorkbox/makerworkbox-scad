// Run from app with node tools/native-icons.mjs after upgrading lucide-react.
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import * as icons from 'lucide-react';
import { copyFileSync, writeFileSync } from 'node:fs';

const out = '../crates/workbox-scad-ui/icons/';
const names = ['Command','Library','SquareSplitHorizontal','FlipHorizontal2','CodeXml','ChevronDown','Save','FolderOpen','Shapes','Play','Pause','Square','Box','SquareCheck','Download','BookOpen','Link',
  'PanelLeft','Terminal','Eye','EyeOff','FilePlus','FileBox','FileCode','FileImage','FileText','FileType','Pin','Upload','RefreshCw','Ruler','PrinterCheck','SquareRoundCorner','PencilRuler','Move3d','Undo2','Settings2','Settings','CircleAlert','TriangleAlert','Info','X','SlidersHorizontal'];
for (const name of names) {
  const svg = renderToStaticMarkup(createElement(icons[name], {
    size: 48, color: '#fff', fill: name === 'Play' ? '#fff' : 'none'
  }));
  writeFileSync(out + name + '.svg', svg + '\n');
}
copyFileSync('node_modules/lucide-react/LICENSE', out + 'LICENSE');
