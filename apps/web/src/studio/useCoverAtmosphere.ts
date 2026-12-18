import {useEffect,useState,type CSSProperties} from "react";
import type {RMusicClient,Track} from "@r-music/sdk";
import {acquireArtwork} from "../artworkCache";
import {extractCoverPalette} from "../coverPalette";

export function useCoverAtmosphere(api:RMusicClient,track:Track|null|undefined,enabled:boolean) {
  const url=enabled?track?.cover_url:undefined;
  const [colors,setColors]=useState<CSSProperties>();
  useEffect(()=>{
    if(!url){setColors(undefined);return;}
    const controller=new AbortController();
    void acquireArtwork(api,url,controller.signal).then(async artwork=>{
      try{
        const image=new Image();
        image.src=artwork.src;
        await image.decode();
        if(controller.signal.aborted)return;
        const palette=extractCoverPalette(image);
        const color=(channels:number[])=>`rgb(${channels.map(channel=>Math.round(channel*255)).join(" ")})`;
        setColors({"--ambient-a":palette.accent,"--ambient-b":color(palette.shade)} as CSSProperties);
      }finally{artwork.release();}
    }).catch(()=>{if(!controller.signal.aborted)setColors(undefined);});
    return()=>controller.abort();
  },[api,url]);
  return colors;
}
