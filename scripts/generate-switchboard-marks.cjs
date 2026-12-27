// The small Graphite mark has no plate or shading. Keep the two diagonals
// distinct even when AppKit supplies the menu bar color.
const { mkdirSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const { Resvg } = require('@resvg/resvg-js');

const root = join(__dirname, '..');
const output = join(root, 'src', 'assets', 'switchboard');
mkdirSync(output, { recursive: true });

function svg(width, height, content) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
  <title>Switchboard AI</title>
  ${content}
</svg>\n`;
}

function tiles(primary, secondary, size, gap) {
  const step = size + gap;
  const tile = `width="${size}" height="${size}" rx="${size * 0.3}"`;
  return `<g fill="${primary}">
    <rect ${tile}/>
    <rect x="${step}" y="${step}" ${tile}/>
  </g>
  <g fill="${secondary}">
    <rect x="${step}" ${tile}/>
    <rect y="${step}" ${tile}/>
  </g>`;
}

for (const [surface, ink, muted] of [
  ['light', '#23252A', '#89909C'],
  ['dark', '#FBFBFE', '#92969F'],
]) {
  const mark = tiles(ink, muted, 7, 2);
  writeFileSync(join(output, `mark-${surface}.svg`), svg(16, 16, mark));

  const wordmark = svg(326, 64, `<g transform="translate(0 12) scale(2.5)">
    ${mark.replaceAll('\n', '\n  ')}
  </g>
  <text x="55" y="46" font-family="system-ui, sans-serif" font-size="40" font-weight="600"
        letter-spacing="-1" textLength="261" lengthAdjust="spacingAndGlyphs" fill="${ink}">Switchboard AI</text>`);
  writeFileSync(join(output, `wordmark-${surface}.svg`), wordmark);
}

// Center a 14 px symbol on the 18 px menu bar canvas.
const template = svg(18, 18, `<g transform="translate(2 2)">
    ${tiles('black', 'rgba(0,0,0,0.58)', 6, 2).replaceAll('\n', '\n  ')}
  </g>`);
writeFileSync(join(output, 'template.svg'), template);
writeFileSync(join(root, 'src-tauri', 'icons', 'tray.png'), new Resvg(template).render().asPng());
