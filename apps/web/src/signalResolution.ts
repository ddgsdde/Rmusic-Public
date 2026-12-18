import type {AudioInfo, Endpoint, Track} from "@r-music/sdk";

type Format = {format?:string;sample_rate?:number;bit_depth?:number};
type Path = (NonNullable<NonNullable<Endpoint["playback"]>["signal_path"]> &
  {source?:Format;transport_format?:Format;mixer_bit_depth?:number}) | undefined;

// Compact transport shows the clock in use. Effective chain precision belongs in the details.
export function outputRateLabel(track: Track | null | undefined, info: AudioInfo | null, path: Path, contextRate = 0) {
  if (!track) return "";
  const valid = (n: number | undefined): n is number => n != null && Number.isFinite(n) && n > 0;
  const label = (hz: number) => hz >= 1e6 ? `${hz / 1e6} MHz` : `${hz / 1000} kHz`;
  if (valid(contextRate)) return label(contextRate);
  if (valid(path?.sample_rate)) return label(path.sample_rate);
  const source = info?.track_id === track.id && valid(info.sample_rate) ? info.sample_rate : track.sample_rate;
  return valid(source) ? `音源 ${label(source)}` : "";
}

export function signalResolution(track: Track | null | undefined, info: AudioInfo | null, path: Path, contextRate = 0) {
  if (!track || !path?.sample_rate) return "";
  const source = info?.track_id === track.id ? info : track;
  const sourceRate = path.source?.sample_rate || source.sample_rate || 0;
  const sourceBits = path.source?.bit_depth || source.bit_depth;
  if (path.sample_type === "dsd_native" || path.sample_type === "dsd_dop") {
    const dsdRate = path.sample_type === "dsd_dop" ? path.sample_rate * 16 : path.sample_rate;
    return `DSD · ${Math.min(sourceRate || dsdRate, dsdRate) / 1e6} MHz`;
  }
  const dsdToPcm = /^(dsf|dff|dsd)$/i.test(path.source?.format || source.format || "");
  const rates = [path.sample_rate, path.mixer_sample_rate, path.transport_format?.sample_rate, contextRate, dsdToPcm ? 0 : sourceRate];
  const depths = [path.bit_depth, path.mixer_bit_depth, path.transport_format?.bit_depth, dsdToPcm ? 0 : sourceBits];
  for (const stage of path.processing ?? []) {
    const transport = /^(?:Remote FLAC transport|Core (?:FLAC transport|PCM conversion)): (\d+) Hz \/ (\d+) bit/.exec(stage);
    if (transport) {
      rates.push(Number(transport[1]));
      depths.push(Number(transport[2]));
    }
  }
  const known = (values: (number | undefined)[]) => values.filter((value): value is number => typeof value === "number" && Number.isFinite(value) && value > 0);
  return [known(depths).length ? `${Math.min(...known(depths))} bit` : "", `${Math.min(...known(rates)) / 1000} kHz`].filter(Boolean).join(" · ");
}
