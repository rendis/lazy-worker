import {StaticCanvas, Path, Ellipse, Rect, Triangle, Polygon, FabricText} from 'fabric'
import {createElement, Pencil, MousePointer2, Highlighter, Shapes, MoveUpRight, Type, Sun, Eraser, EyeOff, Undo2, Redo2, Presentation, X, GripVertical, Settings2, Save, Dot} from 'lucide'
import {free,recognize,arrow} from './ink.js'

const $=s=>document.querySelector(s)
const nav=$('nav'), pop=$('#pop'), home=$('#home'), finish=$('#finish'), paper=$('#paper')
const months=['Ene','Feb','Mar','Abr','May','Jun']
const data=[18,25,36,32,50,63].map((value,i)=>[110+i*158,290-value*3.8])
$('#chart').innerHTML=Array.from({length:8},(_,i)=>`<text x="0" y="${296-i*38}" fill="#575651">${i*10} mil</text><path stroke="#ddd" d="M70 ${290-i*38}H950"/>`).join('')+`<polyline fill="none" stroke="#305c82" stroke-width="3" points="${data.join(' ')}"/>`+data.map(([x,y],i)=>`<circle cx="${x}" cy="${y}" r="7" fill="#305c82"/><text x="${x-14}" y="325">${months[i]}</text>`).join('')+'<text x="554" y="146" font-size="20">32 mil</text>'
const surfaces=['screen','board'].map(id=>({el:$('#'+id),view:new StaticCanvas(id),items:[],redo:[]}))
let current=surfaces[0],tool='p',stroke=null,preview=null,hidden=false
const options={color:'#f9614d',width:5,shape:'ellipse',dash:'solid',fill:'#ffc85a',filled:false,curve:true,both:false,assist:true}
function fit(s){
 const w=s===surfaces[0]?innerWidth:paper.clientWidth,h=s===surfaces[0]?innerHeight:paper.clientHeight
 if(!w||!h)return
 s.view.setDimensions({width:w,height:h})
 const z=Math.min(w/1200,h/750)
 s.view.setViewportTransform([z,0,0,z,(w-1200*z)/2,(h-750*z)/2])
}
onresize=()=>surfaces.forEach(fit)
function shape(o){
 const {points:t,color,width,kind}=o
 const [x,y]=t[0],end=t.at(-1)
 if(kind==='p'||kind==='h')return new Path(free(t,kind==='h'?width*5:width),{fill:color,opacity:kind==='h'?.35:1})
 if(kind==='t')return new FabricText(o.text,{originX:'left',originY:'top',left:x,top:y,fontFamily:'Helvetica',fontSize:24+width*2,fill:color})
 const style={stroke:color,strokeWidth:width,strokeLineCap:'round',strokeLineJoin:'round',fill:o.filled?o.fill:'transparent',strokeDashArray:o.dash==='dot'?[1,width*2]:o.dash==='dash'?[width*3,width*2]:null}
 if(kind==='a')return new Path(arrow(t[0],end,width,o.curve,o.both),{...style,fill:'transparent'})
 const xs=t.map(v=>v[0]),ys=t.map(v=>v[1]),left=Math.min(...xs),top=Math.min(...ys)
 const w=Math.max(...xs)-left,h=Math.max(...ys)-top
 const box={...style,originX:'left',originY:'top',left,top,width:w,height:h}
 if(kind==='rect')return new Rect({...box,rx:8,ry:8})
 if(kind==='triangle')return new Triangle(box)
 if(kind==='star')return new Polygon(Array.from({length:10},(_,i)=>{
 const a=i*Math.PI/5,r=i%2?.23:.5
 return {x:left+w*(.5+r*Math.sin(a)),y:top+h*(.5-r*Math.cos(a))}
 }),style)
 return new Ellipse({...box,rx:w/2,ry:h/2})
}
function paint(s=current){s.view.clear();for(const item of s.items)s.view.add(shape(item))}
function add(item){current.items.push(item);current.redo=[];current.view.add(shape(item))}
function cancelStroke(){if(preview) current.view.remove(preview);stroke=preview=null}
function point(e){
 const {left,top}=current.el.getBoundingClientRect(),[z,,,,dx,dy]=current.view.viewportTransform
 return [(e.clientX-left-dx)/z,(e.clientY-top-dy)/z]
}
function hint(msg){const el=$('#status');el.textContent=msg;el.hidden=false;clearTimeout(hint.timer);hint.timer=setTimeout(()=>el.hidden=true,2400)}
for(const s of surfaces){
 const el=s.el
 el.onpointerdown=e=>{
 if(s!==current||e.button||stroke)return
 pop.hidden=true
 const p=point(e)
 if(tool==='e'){
 const i=s.view.getObjects().map(obj=>obj.containsPoint({x:p[0],y:p[1]})).lastIndexOf(true)
 if(i>=0){s.items.splice(i,1);s.redo=[];paint()}
 return
 }
 if(tool==='t'){const text=prompt('Texto');if(text)add({...options,points:[p],kind:'t',text});return}
 if(!'phag'.includes(tool))return
 el.setPointerCapture(e.pointerId)
 stroke={...options,kind:tool==='g'?options.shape:tool,points:[p]}
 }
 el.onpointermove=e=>{
 if(tool==='l'||tool==='f'){
 $('#spot').style.background=`radial-gradient(circle at ${e.clientX}px ${e.clientY}px, white 1px, red 3px, transparent 12px${tool==='f'?', transparent 96px, #181719ac 135px':''})`
 }
 if(!stroke)return
 stroke.points.push(point(e))
 if(preview)s.view.remove(preview)
 preview=shape(stroke)
 s.view.add(preview)
 }
 el.onpointercancel=cancelStroke
 el.onpointerup=()=>{
 if(!stroke)return
 const item=stroke
 cancelStroke()
 if(item.points.length<2&&item.kind!=='p')return
 const fit=item.assist&&item.kind==='p'&&recognize(item.points)
 if(fit){item.kind=fit;item.converted=true;hint('Figura ajustada · Z recupera el trazo')}
 add(item)
 }
}
function surface(board){
 $('#expand').textContent=paper.matches('.float')?'Ampliar':'Flotante'
 cancelStroke();paper.hidden=!board;current=surfaces[+board];fit(current);choose('p')
}
$('#expand').onclick=()=>{const f=paper.classList.toggle('float');$('#expand').textContent=f?'Ampliar':'Flotante';fit(current)}
$('#back').onclick=()=>surface(false)
paper.classList.add('float')
let offset
$('header').onpointerdown=e=>{
 if(e.target!==$('header')||!paper.matches('.float'))return
 offset=[e.clientX-paper.offsetLeft,e.clientY-paper.offsetTop];e.target.setPointerCapture(e.pointerId)
}
$('header').onpointermove=e=>{
 if(!offset)return
 paper.style.left=Math.max(0,Math.min(innerWidth-paper.offsetWidth,e.clientX-offset[0]))+'px'
 paper.style.top=Math.max(0,Math.min(innerHeight-paper.offsetHeight,e.clientY-offset[1]))+'px'
}
$('header').onlostpointercapture=()=>offset=null
function choose(k){
 cancelStroke();tool=k;hidden=false;$('#spot').style.background=''
 for(const s of surfaces){s.el.style.visibility='';s.el.style.pointerEvents=k==='v'?'none':''}
 for(const b of nav.querySelectorAll('button'))b.classList.toggle('on',b.dataset.key===k)
 pop.hidden=true
}
function menu(help=false){
 pop.hidden=false
 pop.innerHTML=help?'<b>Atajos de la demo</b><p>V Cursor · P Lápiz · H Resaltador · G Figuras · A Flecha · T Texto<br>L Láser · F Foco · E Borrador · I Ocultar trazos · B Pizarra<br>C Estilo · Z Deshacer · Y Rehacer · S Guardar · Esc Cerrar</p>':
 `<b>Estilo del trazo</b>
 <label>Color <input type="color" id="color"></label><label>Grosor <input id="width" type="range" min="2" max="14"></label>
 <label>Ayuda geométrica <input type="checkbox" id="assist"></label>
 <label>Figura <select id="shape"><option value="ellipse">Elipse</option><option value="rect">Rectángulo</option><option value="triangle">Triángulo</option><option value="star">Estrella</option></select></label>
 <label>Borde <select id="dash"><option value="solid">Continuo</option><option value="dot">Puntos</option><option value="dash">Guiones</option></select></label>
 <label>Relleno <input type="checkbox" id="filled"><input id="fill" type="color"></label>
 <label>Flecha curva <input id="curve" type="checkbox"></label><label>Doble punta <input id="both" type="checkbox"></label>`
 for(const el of pop.querySelectorAll('input,select')){
 const key=el.id,attr=el.type==='checkbox'?'checked':'value'
 el[attr]=options[key]
 el.oninput=()=>{options[key]=key==='width'?+el.value:el[attr];$('[data-key=c]').style.color=options.color}
 }
}
function action(k){
 cancelStroke()
 const {items,redo}=current
 if('vphgatlfe'.includes(k)&&k.length===1){choose(k);if(k==='g'||k==='a')menu();return}
 pop.hidden=true
 if(k==='b')surface(paper.hidden)
 if(k==='c'||k==='?')menu(k==='?')
 if(k==='i'){hidden=!hidden;current.el.style.visibility=hidden?'hidden':'';$('#spot').style.background='';hint(hidden?'Trazos ocultos · I para mostrar':'Trazos visibles')}
 if(k==='z'&&items.length){
 const item=items.pop();redo.push(item)
 if(item.converted)items.push({...item,kind:'p',converted:false})
 paint()
 }
 if(k==='y'&&redo.length){const item=redo.pop();if(item.converted)items.pop();items.push(item);paint()}
 if(k==='x'||k==='s'){
 if(!surfaces.some(s=>s.items.length)){home.showModal();return}
 $('#discard').textContent='Descartar…';finish.showModal()
 }
}
for(const [k,label,icon] of [['v','Cursor',MousePointer2],['p','Lápiz',Pencil],['h','Resaltador',Highlighter],['a','Flecha',MoveUpRight],['g','Figuras',Shapes],['t','Texto',Type],['l','Láser',Dot],['f','Foco',Sun],['e','Borrador',Eraser],['c','Estilo',Settings2],['z','Deshacer',Undo2],['y','Rehacer',Redo2],['i','Ocultar trazos',EyeOff],['b','Pizarra',Presentation],['s','Guardar',Save],['?','Atajos'],['x','Terminar',X]]){
 if('cib'.includes(k))nav.append(document.createElement('i'))
 const b=document.createElement('button');b.dataset.key=k;b.title=label+' · '+k.toUpperCase();b.ariaLabel=b.title
 b.append(icon?createElement(icon):'?');b.onclick=()=>action(k);nav.append(b)
}
onkeydown=e=>{
 if(home.open||finish.open||e.metaKey||e.ctrlKey||e.target.matches('input,select'))return
 if(e.key==='Escape'){if(!pop.hidden)pop.hidden=true;else action('x');return}
 action(e.key.toLowerCase())
}
$('#start').onclick=()=>{home.close();surface(false)}
$('#fresh').onclick=()=>{home.close();paper.classList.add('float');$('#expand').textContent='Ampliar';surface(true)}
$('#example').onclick=()=>{
 home.close();paper.classList.remove('float');surface(true)
 const sample=(kind,points,extra={})=>add({...options,kind,points,...extra})
 for(const [i,text] of ['Visitas','Prueba','Compra'].entries()){
 const x=120+350*i
 sample('rect',[[x,190],[x+235,300]],{color:'#244b48',width:3,fill:'#e2f2eb',filled:true})
 sample('t',[[x+54,224]],{text,color:'#203d3b'})
 if(i<2)sample('a',[[x+248,245],[x+335,245]],{curve:false,color:'#244b48',width:4})
 }
 sample('p',[[450,320],[506,313],[604,311],[736,320],[705,325],[493,333]],{width:7})
 sample('a',[[721,336],[885,448]])
 sample('t',[[708,478]],{text:'¿Qué falla aquí?'})
 sample('star',[[336,422],[459,545]],{fill:'#ffe7a0',filled:true,dash:'dash',width:3})
}
$('#cancel').onclick=()=>finish.close()
$('#discard').onclick=e=>{
 if(e.target.textContent==='Descartar…'){e.target.textContent='Confirmar descarte';return}
 for(const s of surfaces){s.items=[];s.redo=[];paint(s)}
 finish.close();home.showModal()
}
$('#save').onclick=()=>{
 const a=document.createElement('a')
 a.href=URL.createObjectURL(new Blob([JSON.stringify({study:1,pages:surfaces.map(s=>s.items)})],{type:'application/json'}))
 a.download=($('#name').value.trim()||'Pizarra')+'.study.json'
 a.click();setTimeout(()=>URL.revokeObjectURL(a.href),30000);finish.close()
}
$('#open').onclick=()=>$('#file').click()
$('#file').onchange=async e=>{
 const file=e.target.files[0];if(!file)return
 e.target.value=''
 try{
 if(file.size>2e6)throw Error()
 const {study,pages}=JSON.parse(await file.text())
 if(study!==1||!Array.isArray(pages)||pages.length!==2||pages.some(p=>!Array.isArray(p)||p.length>500))throw Error()
 for(const o of pages.flat()){
 if(!['p','h','a','t','rect','ellipse','triangle','star'].includes(o.kind)||!Number.isInteger(o.width)||o.width<2||o.width>14||
 ![o.color,o.fill].every(c=>typeof c==='string'&&/^#[\da-f]{6}$/i.test(c))||
 (o.kind==='t'&&(typeof o.text!=='string'||o.text.length>2000))||
 !Array.isArray(o.points)||!o.points.length||o.points.length>10000||
 !o.points.every(p=>Array.isArray(p)&&p.length===2&&p.every(n=>Number.isFinite(n)&&Math.abs(n)<10000)))throw Error()
 shape(o)
 }
 surfaces.forEach((s,i)=>{s.items=pages[i];s.redo=[];paint(s)})
 home.close();surface(!!pages[1].length)
 }catch{$('#error').textContent='No se pudo abrir esta copia de prueba.'}
}
onresize();home.showModal()
