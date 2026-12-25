const fs=require('fs'); const {Resvg}=require('@resvg/resvg-js'); const {PNG}=require('pngjs');
for(const name of ['claude','openai']){
 let svg=fs.readFileSync(`src/assets/${name}.svg`,'utf8');
 let image=PNG.sync.read(new Resvg(svg,{fitTo:{mode:'width',value:512}}).render().asPng());
 let x0=512,y0=512,x1=0,y1=0; for(let y=0;y<512;y++)for(let x=0;x<512;x++)if(image.data[(y*512+x)*4+3]>2){x0=Math.min(x0,x);y0=Math.min(y0,y);x1=Math.max(x1,x);y1=Math.max(y1,y)}
 const size=name==='openai'?716:24, scale=size/512;
 svg=svg.replace(/viewBox="[^"]+"/,`viewBox="${x0*scale} ${y0*scale} ${(x1-x0+1)*scale} ${(y1-y0+1)*scale}"`); if(name==='claude') svg=svg.replace('<svg ','<svg fill="white" ');
 fs.writeFileSync(`src/assets/${name}-normalized.svg`,svg);
 let im=PNG.sync.read(new Resvg(svg,{fitTo:{mode:'width',value:80}}).render().asPng());
 let mask=Buffer.alloc(128*128), png=new PNG({width:128,height:128});
 let ox=Math.floor((128-im.width)/2),oy=Math.floor((128-im.height)/2);
 for(let y=0;y<im.height;y++)for(let x=0;x<im.width;x++){let a=im.data[(y*im.width+x)*4+3], p=(y+oy)*128+x+ox; mask[p]=a; png.data[p*4]=255;png.data[p*4+1]=255;png.data[p*4+2]=255;png.data[p*4+3]=a;}
 fs.writeFileSync(`src/assets/${name}-mask.bin`,mask);fs.writeFileSync(`src/assets/${name}-mark.png`,PNG.sync.write(png));
}

// Preserve the original artwork for entries without a profile color.
const png = fs.readFileSync('src/assets/antigravity-google-logo.png');
const editorMarks = {
  'cursor-light': fs.readFileSync('src/assets/CUBE_2D_LIGHT.svg'),
  'cursor-dark': fs.readFileSync('src/assets/CUBE_2D_DARK.svg'),
  cursor: fs.readFileSync('src/assets/CUBE_25D.svg'),
  antigravity: `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 256 256">
    <image width="256" height="256" xlink:href="data:image/png;base64,${png.toString('base64')}"/>
  </svg>`,
};
function centeredLogo(svg, height) {
  const mark = PNG.sync.read(new Resvg(svg, { fitTo: { mode: 'height', value: height } }).render().asPng());
  const canvas = new PNG({width: 128, height: 128});
  const left = Math.floor((canvas.width - mark.width) / 2);
  const top = Math.floor((canvas.height - mark.height) / 2);
  if (left < 0 || top < 0) throw new Error('Artwork exceeds the icon bounds');
  PNG.bitblt(mark, canvas, 0, 0, mark.width, mark.height, left, top);
  return canvas.data;
}
for (const [name, svg] of Object.entries(editorMarks)) {
  fs.writeFileSync(`src/assets/${name}-rgba.bin`, centeredLogo(svg, 92));
}

// Colored profiles all use a single foreground mask over the selected fill.
for (const [name, svg, height] of [
  ['cursor', editorMarks['cursor-dark'], 86],
  ['antigravity', fs.readFileSync('src/assets/Google-Antigravity-Icon-White.svg'), 102],
]) {
  const rgba = centeredLogo(svg, height);
  const mask = rgba.filter((_, i) => i % 4 === 3);
  fs.writeFileSync(`src/assets/${name}-mask.bin`, mask);
}
