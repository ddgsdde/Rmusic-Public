import { useRef, useState, type CSSProperties } from "react";
import { formatTime } from "./lyrics";

export function SeekSlider({ position, duration, bufferedEnd, disabled, seek }: {
  position: number;
  duration: number;
  bufferedEnd?: number;
  disabled: boolean;
  seek: (position: number) => void;
}) {
  const start = useRef<number | null>(null);
  const [preview, setPreview] = useState<number | null>(null);
  const shown = Math.max(0, duration > 0 ? Math.min(preview ?? position, duration) : (preview ?? position));
  const percent = (seconds: number) => duration > 0 ? Math.max(0, Math.min(100, 100 * seconds / duration)) : 0;
  function cancel() {
    start.current = null;
    setPreview(null);
  }
  return <>
    <time>{formatTime(shown)}</time>
    <input type="range" aria-label="播放进度" min={0} max={duration || 1} step={0.1}
      value={duration > 0 ? shown : 0} disabled={disabled} data-buffered={bufferedEnd !== undefined || undefined}
      style={{ "--progress": `${percent(shown)}%`, "--buffered": `${percent(bufferedEnd ?? 0)}%` } as CSSProperties}
      onPointerDown={event => {
        if (event.button !== 0) return;
        start.current = event.currentTarget.valueAsNumber;
        setPreview(start.current);
        event.currentTarget.setPointerCapture?.(event.pointerId);
      }}
      onChange={event => {
        const next = event.currentTarget.valueAsNumber;
        if (start.current === null) seek(next);
        else setPreview(next);
      }}
      onPointerUp={event => {
        if (start.current === null) return;
        const next = event.currentTarget.valueAsNumber;
        const changed = next !== start.current;
        cancel();
        if (changed && !disabled) seek(next);
      }}
      onPointerCancel={cancel}
      onLostPointerCapture={cancel}
    />
    <time>{formatTime(duration)}</time>
  </>;
}
