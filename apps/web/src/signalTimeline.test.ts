import {expect,it} from "vitest";
import {signalTimeline} from "./signalTimeline";
import type {Zone} from "@r-music/sdk";
const zone={volume:1,track:{format:"flac",bit_depth:24,sample_rate:96000}} as Zone;
const path={sample_rate:96000,bit_depth:24,exclusive:true,bit_perfect_eligible:true};
it("only labels the software path eligible when every stage supports it",()=>{
 const timeline=(changes:Partial<typeof path>&{processing?:string[]})=>signalTimeline(zone,null,{...path,...changes},undefined,0,false,0);
 expect(timeline({}).rating).toBe("无损");
 expect(timeline({}).integrity).toContain("软件链");
 for(const changed of [{sample_rate:48000},{bit_depth:16},{exclusive:false},{processing:["Core DSP f64"]},{processing:["Software volume"]},{processing:["Core stream conversion: PCM"]}]){
  expect(timeline(changed).rating).toBe("强化");
  expect(timeline(changed).integrity).not.toContain("符合条件");
 }
 expect(timeline({processing:["Core Opus transport: 128 kbps"]}).rating).toBe("有损");
 expect(signalTimeline(zone,null,undefined,undefined,0,false,0).rating).toBe("待确认");
});
