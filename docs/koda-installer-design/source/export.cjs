// Run with Node.js 18.17+ and sharp 0.34.5. The editable SVGs are the design sources.
const fs = require('node:fs');
const path = require('node:path');
const sharp = require('sharp');
const out = path.resolve(__dirname, '../assets');
const scales = [100, 125, 150, 175, 200, 250, 300];
const logo = path.join(__dirname, 'icon-master-1254.png');
const render = (key, width) => sharp(path.join(__dirname, `${key}-light.svg`), {density: 288})
  .resize(width).png({compressionLevel: 9});

async function exportArt() {
  fs.mkdirSync(out, {recursive:true});
  for (const key of ['folder', 'warning', 'error', 'info']) {
    await render(key, 72).toFile(path.join(out, `${key}-light.png`));
  }
  for (const scale of scales) {
    const px = n => n * scale / 100;
    await render('header', px(720)).removeAlpha().toFile(path.join(out, `header-light-${scale}.png`));
    const layers = [
      {input:await sharp(logo).resize(px(96)).png().toBuffer(), left:0, top:px(4)},
      {input:await render('badge', px(40)).toBuffer(), left:px(72), top:px(72)}
    ];
    await sharp({create:{width:px(112), height:px(112), channels:4, background:'#00000000'}})
      .composite(layers).png({compressionLevel:9}).toFile(path.join(out, `complete-light-${scale}.png`));
  }
  for (const w of [16,20,24,28,32,40,48,64,96,128,256,512]) {
    await sharp(logo).resize(w).png({compressionLevel:9}).toFile(path.join(out, `koda-${w}.png`));
  }
  const files=[];
  for (const name of fs.readdirSync(out).sort().filter(n=>/\.(ico|png)$/.test(n))) {
    const data=fs.readFileSync(path.join(out,name));
    const m=name.endsWith('.png')?await sharp(data).metadata():null;
    const dimensions=m?{width:m.width,height:m.height,alpha:m.hasAlpha}:{sizes:Array.from({length:data.readUInt16LE(4)},(_,i)=>data[6+16*i]||256)};
    files.push({name,...dimensions,bytes:data.length});
  }
  fs.writeFileSync(path.join(out,'manifest.json'),JSON.stringify({scales,files},null,2)+'\n');
  console.log(files.length,'images,',files.reduce((n,f)=>n+f.bytes,0),'bytes');
}
exportArt().catch(e=>{console.error(e);process.exitCode=1});
