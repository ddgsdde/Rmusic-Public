import {useLayoutEffect,useRef,type ReactNode} from "react";

type Item<T extends string> = {id:T;label:string};

export function useSlidingIndicator(active:string) {
  const group=useRef<HTMLElement>(null),indicator=useRef<HTMLSpanElement>(null);
  useLayoutEffect(()=>{
    const root=group.current,element=indicator.current;
    if(!root||!element)return;
    const selected=root.querySelector<HTMLElement>('button[aria-current="page"], button[aria-selected="true"]');
    const place=()=>{
      if(!selected){element.style.opacity="0";return;}
      element.style.setProperty("--slide-x",selected.offsetLeft+"px");
      element.style.setProperty("--slide-y",selected.offsetTop+"px");
      element.style.setProperty("--slide-w",selected.offsetWidth+"px");
      element.style.setProperty("--slide-h",selected.offsetHeight+"px");
      element.style.opacity="1";
    };
    place();
    if(typeof ResizeObserver==="undefined")return;
    const observer=new ResizeObserver(place);
    observer.observe(root);
    if(selected)observer.observe(selected);
    return()=>observer.disconnect();
  },[active]);
  return {group,indicator};
}

export function SlidingTabs<T extends string>({label,items,selected,select,children}:{label:string;items:readonly Item<T>[];selected:T;select:(id:T)=>void;children?:ReactNode}) {
  const {group,indicator}=useSlidingIndicator(selected);
  return <nav className="editorial-tabs" aria-label={label} ref={group}>
    <span aria-hidden="true" className="editorial-indicator" ref={indicator}/>
    {items.map(item=><button key={item.id} type="button" aria-current={item.id===selected?"page":undefined}
      onClick={()=>select(item.id)}>{item.label}</button>)}
    {children}
  </nav>;
}
