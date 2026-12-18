import {useLayoutEffect,useRef,type ReactNode,type RefObject,type MouseEvent} from "react";
import {createPortal} from "react-dom";
import {X} from "lucide-react";

type PanelProps={title:string;onClose:()=>void;children:ReactNode;wide?:boolean;closeDisabled?:boolean};

// Capture the initiating control even in Safari, where pointer activation need not move focus.
let trigger:HTMLElement|null=null;
export function rememberTrigger(event:MouseEvent){
 if(event.target instanceof Element&&!event.target.closest(".anchored-panel,.signal-popover")){
   trigger=event.target.closest<HTMLElement>("button,[role=button]");
 }
}
export function useAnchor(ref:RefObject<HTMLElement|null>,active:boolean,close?:()=>void){
 const dismiss=useRef(close);
 dismiss.current=close;
 useLayoutEffect(()=>{
  const el=ref.current;
  if(!active||!el)return;
  const anchor=trigger?.isConnected?trigger:document.activeElement;
  const topmost=()=>Array.from(document.querySelectorAll(".anchored-panel,.signal-popover")).at(-1)===el;
  const place=()=>{
   if(!anchor?.isConnected)return;
   if(anchor===document.body){el.style.left="12px";el.style.top="72px";return;}
   const r=anchor.getBoundingClientRect();
   const above=r.top-18,below=innerHeight-r.bottom-18;
   const up=above>below;
   const limit=Math.min(520,innerHeight-24,Math.max(180,above,below));
   el.style.setProperty("--panel-limit",limit+"px");
   const x=Math.max(12,Math.min(innerWidth-12-el.offsetWidth,r.left+(r.width-el.offsetWidth)/2));
   const y=Math.max(12,Math.min(innerHeight-12-el.offsetHeight,up?r.top-el.offsetHeight-8:r.bottom+8));
   el.style.left=x+"px";el.style.top=y+"px";
   el.style.transformOrigin=(r.left+r.width/2-x)+"px "+(up?"bottom":"top");
  };
  const outside=(e:Event)=>{
   if(topmost()&&e.target instanceof Node&&!el.contains(e.target)&&!anchor?.contains(e.target)&&!document.querySelector('[aria-modal=true]'))dismiss.current?.();
  };
  const key=(e:KeyboardEvent)=>{
   if(topmost()&&e.key==="Escape"&&!document.querySelector('[aria-modal=true]')){
    e.preventDefault();e.stopImmediatePropagation();dismiss.current?.();
    if(anchor instanceof HTMLElement)anchor.focus({preventScroll:true});
   }
  };
  place();
  const observer=typeof ResizeObserver==="undefined"?null:new ResizeObserver(place);
  observer?.observe(el);
  window.addEventListener("resize",place);
  window.addEventListener("scroll",place,true);
  document.addEventListener("pointerdown",outside,true);
  document.addEventListener("keydown",key,true);
  return ()=>{
   observer?.disconnect();
   window.removeEventListener("resize",place);window.removeEventListener("scroll",place,true);
   document.removeEventListener("pointerdown",outside,true);document.removeEventListener("keydown",key,true);
  };
 },[active,ref]);
}
export function AnchoredPanel({title,onClose,children,closeDisabled,wide}:PanelProps){
 const ref=useRef<HTMLElement>(null);
 useAnchor(ref,true,closeDisabled?undefined:onClose);
 const panel=<section ref={ref} role="dialog" aria-label={title} className={"anchored-panel"+(wide?" wide":"")}>
  <header><h2>{title}</h2><button type="button" aria-label="关闭" disabled={closeDisabled} onClick={onClose}><X size={17}/></button></header>{children}
 </section>;
 return document.querySelector(".studio-app")?createPortal(panel,document.body):panel;
}

export function QuickSettings({children,...props}:PanelProps) {
 return <AnchoredPanel {...props}><div className="quick-settings-body">{children}</div></AnchoredPanel>;
}
