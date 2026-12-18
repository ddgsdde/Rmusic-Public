import {useLayoutEffect,useRef} from "react";

export type AlbumArtwork={cover?:string|null;origin?:DOMRect};
export function albumArtwork(el:HTMLElement,cover?:string|null):AlbumArtwork {
  return {cover,origin:el.querySelector(".cover")?.getBoundingClientRect()};
}

export function useAlbumFlight(id:string,origin?:DOMRect) {
  const landing=useRef<HTMLDivElement>(null);
  useLayoutEffect(()=>{
    const sleeve=landing.current;
    if(!sleeve||!origin?.width||!sleeve.animate||matchMedia("(prefers-reduced-motion: reduce)").matches)return;
    const target=sleeve.getBoundingClientRect();
    if(!target.width)return;
    const animation=sleeve.animate([
      {transform:`translate(${origin.left-target.left}px, ${origin.top-target.top}px) scale(${origin.width/target.width}, ${origin.height/target.height})`},
      {transform:"none"},
    ],{duration:460,easing:"cubic-bezier(.22,1,.36,1)"});
    return()=>animation.cancel();
  },[id,origin]);
  return landing;
}
