const fs=require('node:fs')
process.chdir(__dirname)
const read=p=>fs.readFileSync(p,'utf8')
const lib=p=>read('node_modules/'+p)
const icons=JSON.parse(lib('lucide-static/icon-nodes.json'))
const used={}
for(const name of 'search plus sun book-open star list-checks book calendar-days chevron-left chevron-right settings pen-line leaf eye maximize-2 minimize-2 x square-pen'.split(' ')){
 if(!icons[name]) throw Error(name)
 used[name]=icons[name]
}
const deps=['marked/lib/marked.umd.js','dompurify/dist/purify.min.js'].map(p=>lib(p).replace(/^.*sourceMappingURL=.*$/gm,l=>l.trim().startsWith('//#')?'':l)).join('\n;\n')
const licenses=['lucide-static','marked','dompurify'].map(n=>n+'\n'+lib(n+'/'+fs.readdirSync('node_modules/'+n).find(f=>/^license/i.test(f)))).join('\n')
fs.writeFileSync('ChronoFolio.html',read('ui.html').replace('</body>',()=> '<!--'+licenses.replaceAll('--','—')+'--></body>').replace('/*libs*/',()=>deps+'\n;const icons='+JSON.stringify(used)+';'))
