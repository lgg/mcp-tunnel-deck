/* TunnelDeck optical material. The convex bevel follows lgg.github.io's flowLens model.
   No desktop capture, continuous frame loop, per-pointer IPC or layout redraw. */
(function(){
"use strict";
const NS="http://www.w3.org/2000/svg";
const clamp=(v,min,max)=>Math.max(min,Math.min(max,v));
function bevelVector(x,y,w,h,r,bevel){
 const ax=x-w/2,ay=y-h/2,qx=Math.abs(ax)-(w/2-r),qy=Math.abs(ay)-(h/2-r);
 const ox=Math.max(qx,0),oy=Math.max(qy,0),len=Math.hypot(ox,oy);
 const d=r-len-Math.min(Math.max(qx,qy),0);
 if(d<=0||d>=bevel)return [0,0];
 let nx=0,ny=0;
 if(len>0){nx=ox/len*Math.sign(ax);ny=oy/len*Math.sign(ay)}
 else if(qx>=qy)nx=Math.sign(ax);else ny=Math.sign(ay);
 const t=d/bevel,amount=10*Math.sin(Math.PI*t)*Math.pow(1-t,.55);
 return [-nx*amount,-ny*amount]
}
function lensGeometry(w,h,r){w=Math.round(w);h=Math.round(h);if(w<32||h<32||w>1400||h>1000)return null;return {w,h,r:Math.min(Math.max(1,r),w/2,h/2),bevel:Math.min(23,w/3,h/3),pw:Math.ceil(w/3),ph:Math.ceil(h/3)}}
function lensPixels(data,g){const {w,h,r,bevel,pw,ph}=g;for(let iy=0;iy<ph;iy++){const y=(iy+.5)*h/ph;for(let ix=0;ix<pw;ix++){const x=(ix+.5)*w/pw;let dx=0,dy=0;if(x<bevel+r||x>w-bevel-r||y<bevel+r||y>h-bevel-r)[dx,dy]=bevelVector(x,y,w,h,r,bevel);const n=(iy*pw+ix)*4;data[n]=Math.round(255*clamp(.5+dx/24,0,1));data[n+1]=Math.round(255*clamp(.5+dy/24,0,1));data[n+2]=128;data[n+3]=255}}return data}
function pointInRect(x,y,r){return {x:Math.round(clamp(x-r.left,0,r.width)),y:Math.round(clamp(y-r.top,0,r.height))}}
if(typeof module!=="undefined"&&module.exports)module.exports={bevelVector,lensGeometry,lensPixels,pointInRect};
if(typeof window==="undefined"||typeof document==="undefined")return;
const motion=matchMedia("(prefers-reduced-motion: reduce)"),transparency=matchMedia("(prefers-reduced-transparency: reduce)");
const fine=matchMedia("(hover: hover) and (pointer: fine)");
const targets="button:not(:disabled), .glass-choice, .glass-choice-option, .adapter-card, .connection-card, .metric, .catalog-card, .setup-feature, .version-info, .mini, .tray, .app-dialog, .wizard-symbol, .panel, details>summary";
const opticalSurfaces=".workspace .panel, .workspace .connection-card, .workspace .catalog-card, .workspace .setup-feature, .workspace .glass-choice, .workspace button:not(.primary):not(.subtle)";
let active=null,point=null,frame=0,retired=[];
function remove(entry){clearTimeout(entry.timer);entry.clip.remove();const i=retired.indexOf(entry);if(i>=0)retired.splice(i,1)}
function retire(){if(!active)return;const e=active;active=null;e.clip.classList.remove("lit");retired.push(e);e.timer=setTimeout(()=>remove(e),420);while(retired.length>3)remove(retired[0])}
function stop(){if(frame)cancelAnimationFrame(frame);frame=0;point=null;retire();setHoverSurface(null)}
function flush(){frame=0;if(!point||document.hidden||motion.matches||!fine.matches){stop();return}const {target,x,y}=point;if(!target.isConnected||target.closest("[hidden],[inert]")){stop();return}
 if(active?.target!==target){setHoverSurface(target.matches(opticalSurfaces)?target:null);retire();const existing=retired.find(e=>e.target===target);if(existing){clearTimeout(existing.timer);retired.splice(retired.indexOf(existing),1);active=existing}else{const clip=document.createElement("span"),light=document.createElement("span");clip.className="td-glass-highlight";clip.setAttribute("aria-hidden","true");light.className="td-glass-light";clip.append(light);target.append(clip);active={target,clip,light,timer:0}}}
 const r=target.getBoundingClientRect(),p=pointInRect(x,y,r);active.light.style.transform="translate3d("+(p.x-130)+"px,"+(p.y-95)+"px,0)";active.clip.classList.add("lit");
}
document.addEventListener("pointermove",e=>{if(e.pointerType==="touch"||e.buttons||motion.matches||!fine.matches||document.hidden){stop();return}const target=e.target instanceof Element?e.target.closest(targets):null;if(!target){stop();return}point={target,x:e.clientX,y:e.clientY};if(!frame)frame=requestAnimationFrame(flush)},{passive:true});
document.addEventListener("pointerout",e=>{if(!e.relatedTarget||!(e.relatedTarget instanceof Element)||e.relatedTarget.closest(targets)!==(point?.target||active?.target))stop()},{passive:true});
document.addEventListener("visibilitychange",()=>{if(document.hidden){stop();for(const e of [...retired])remove(e)}});window.addEventListener("blur",stop);motion.addEventListener("change",stop);fine.addEventListener("change",stop);
function svg(tag,attrs){const n=document.createElementNS(NS,tag);for(const [k,v] of Object.entries(attrs||{}))n.setAttribute(k,String(v));return n}
let defs,serial=0,modal=null,observer=null,timer=0,currentKey="";
const cache=new Map();
const supported=typeof CSS!=="undefined"&&CSS.supports("backdrop-filter",'url("#td-optics-probe")')&&typeof ResizeObserver!=="undefined";
function getDefs(){if(defs)return defs;const root=svg("svg",{width:0,height:0,"aria-hidden":"true",focusable:"false",class:"td-optics-defs"});defs=svg("defs");root.append(defs);document.body.append(root);return defs}
function makeLens(g){const key=[g.w,g.h,g.r,g.bevel].join(":");let entry=cache.get(key);if(entry){cache.delete(key);cache.set(key,entry);return {key,entry}}
 const canvas=document.createElement("canvas");canvas.width=g.pw;canvas.height=g.ph;const ctx=canvas.getContext("2d");if(!ctx)return null;
 const data=ctx.createImageData(g.pw,g.ph);lensPixels(data.data,g);ctx.putImageData(data,0,0);
 const id="td-optics-"+(++serial),filter=svg("filter",{id,filterUnits:"userSpaceOnUse",primitiveUnits:"userSpaceOnUse",x:0,y:0,width:g.w,height:g.h,"color-interpolation-filters":"sRGB"});
 filter.append(svg("feImage",{href:canvas.toDataURL("image/png"),x:0,y:0,width:g.w,height:g.h,preserveAspectRatio:"none",result:"bevel"}),svg("feDisplacementMap",{in:"SourceGraphic",in2:"bevel",scale:24,xChannelSelector:"R",yChannelSelector:"G"}));getDefs().append(filter);
 entry={id,filter};cache.set(key,entry);while(cache.size>4){const old=cache.keys().next().value;if(old===key)break;cache.get(old).filter.remove();cache.delete(old)}return {key,entry}
}
function clearLens(){if(modal){modal.classList.remove("td-refractive");modal.style.removeProperty("--td-lens")}currentKey=""}
function closeDialog(dialog){if(dialog&&dialog!==modal)return;clearTimeout(timer);timer=0;observer?.disconnect();observer=null;clearLens();modal=null}
function applyLens(){timer=0;if(!supported||!modal?.isConnected||!modal.open||transparency.matches||motion.matches||document.hidden)return;const r=parseFloat(getComputedStyle(modal).borderTopLeftRadius)||22;const g=lensGeometry(modal.clientWidth,modal.clientHeight,r);if(!g){clearLens();return}const key=[g.w,g.h,g.r,g.bevel].join(":");if(key===currentKey)return;try{const result=makeLens(g);if(result){modal.style.setProperty("--td-lens",'url("#'+result.entry.id+'")');modal.classList.add("td-refractive");currentKey=result.key}}catch{clearLens()}}
function scheduleLens(delay){clearTimeout(timer);timer=setTimeout(applyLens,delay)}
function openDialog(dialog){closeSurface();setHoverSurface(null);closeDialog();modal=dialog;if(!supported||transparency.matches||motion.matches)return;observer=new ResizeObserver(()=>{clearLens();scheduleLens(180)});observer.observe(dialog);scheduleLens(220)}

let hoveredSurface=null,popupSurface=null,surfaceTarget=null,surfaceTimer=0,surfaceObserver=null;
function resetSurface(){clearTimeout(surfaceTimer);surfaceTimer=0;surfaceObserver?.disconnect();surfaceObserver=null;if(surfaceTarget){surfaceTarget.classList.remove("td-surface-lens");surfaceTarget.style.removeProperty("--td-surface-lens")}surfaceTarget=null}
function applySurface(){
 surfaceTimer=0;const target=surfaceTarget;if(!target?.isConnected||!supported||transparency.matches||motion.matches||modal?.open||document.hidden)return;
 const r=parseFloat(getComputedStyle(target).borderTopLeftRadius)||12,g=lensGeometry(target.clientWidth,target.clientHeight,r);if(!g)return;
 try{const result=makeLens(g);if(result&&target===surfaceTarget){target.style.setProperty("--td-surface-lens",'url("#'+result.entry.id+'")');target.classList.add("td-surface-lens")}}catch{target.classList.remove("td-surface-lens");target.style.removeProperty("--td-surface-lens")}
}
function refreshSurface(){
 const target=popupSurface||hoveredSurface;resetSurface();if(!target?.isConnected||!supported||transparency.matches||motion.matches||modal?.open||document.hidden)return;
 surfaceTarget=target;surfaceObserver=new ResizeObserver(()=>{target.classList.remove("td-surface-lens");clearTimeout(surfaceTimer);surfaceTimer=setTimeout(applySurface,140)});surfaceObserver.observe(target);surfaceTimer=setTimeout(applySurface,120);
}
function setHoverSurface(target){if(hoveredSurface===target)return;hoveredSurface=target;if(!popupSurface)refreshSurface()}
function openSurface(target){popupSurface=target;refreshSurface()}
function closeSurface(target){if(target&&target!==popupSurface)return;popupSurface=null;refreshSurface()}
window.addEventListener("blur",()=>{hoveredSurface=null;popupSurface=null;resetSurface()});
document.addEventListener("visibilitychange",()=>{if(document.hidden){hoveredSurface=null;popupSurface=null;resetSurface()}});
transparency.addEventListener("change",()=>{if(modal?.open)openDialog(modal);else refreshSurface()});motion.addEventListener("change",()=>{if(modal?.open)openDialog(modal);else refreshSurface()});
document.addEventListener("visibilitychange",()=>{if(document.hidden){clearTimeout(timer);clearLens()}else if(supported&&!transparency.matches&&modal?.open)scheduleLens(180)});
window.TunnelGlass={openDialog,closeDialog,openSurface,closeSurface,stop,capabilities:()=>({pointer:fine.matches&&!motion.matches&&!document.hidden,refraction:supported&&!transparency.matches&&!motion.matches})};
})();
