// Opt-in virtual output verification. This test never selects a physical/default device.
#include "../native/coreaudio.h"
#include <assert.h>
#include <stdio.h>
#include <unistd.h>
int main(void) {
    RMOutput *output=NULL;
    assert(rm_open("BlackHole2ch_UID",48000,2,0,24,0,500,&output)==0);
    assert(rm_rate(output)==48000);
    uint8_t silence[24000*8]={0};
    assert(rm_write_final(output,silence,24000)==24000);
    assert(rm_start(output)==0);
    RMProgress progress={0};
    for(int i=0;i<100&&!progress.played;i++) {
        assert(rm_progress(output,&progress)==0);
        usleep(1000);
    }
    assert(progress.played>0&&progress.played<24000);
    assert(rm_user_pause(output,1)==0);
    assert(rm_progress(output,&progress)==0&&!progress.running);
    uint64_t paused_at=progress.played;
    usleep(50000);
    assert(rm_progress(output,&progress)==0&&progress.played==paused_at&&progress.device_ns==0);
    assert(rm_user_pause(output,0)==0);
    rm_pause(output,0);
    for(int i=0;i<200;i++) {
        assert(rm_progress(output,&progress)==0);
        assert(progress.played>=paused_at&&progress.played<=24000);
        if(progress.played==24000) break;
        usleep(5000);
    }
    assert(progress.played==24000);assert(progress.device_ns>0);assert(progress.underrun==0);
    rm_close(output);
    puts("PASS: BlackHole stopped for pause, resumed with a fresh device clock, and drained exactly 24000 silent frames");
}
