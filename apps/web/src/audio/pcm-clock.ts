const MAX_BROWSER_RATE = 192_000;
const commonRates = [8_000, 11_025, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

function integerRelatedRates(first: number, second: number) {
  return first > 0 && second > 0 && (first % second === 0 || second % first === 0);
}

export function browserClockCandidates(source: number) {
  if (!Number.isInteger(source) || source < 8_000) return [];
  const family = source % 44_100 === 0 ? 44_100 : source % 48_000 === 0 ? 48_000 : 0;
  const related = commonRates.filter(rate => rate !== source && integerRelatedRates(source, rate));
  const rank = (rate: number) => (family && rate % family !== 0 ? 2 : 0) + Number(rate > source);
  related.sort((a, b) => rank(a) - rank(b) || Math.abs(a - source) - Math.abs(b - source));
  return source <= MAX_BROWSER_RATE ? [source, ...related] : related;
}

export function openBrowserClock(candidates: number[], current?: AudioContext | null) {
  for (const sampleRate of candidates) {
    if (current?.sampleRate === sampleRate) return current;
    try {
      return new AudioContext({sampleRate});
    } catch (error) {
      if (!(error instanceof DOMException) || error.name !== "NotSupportedError") throw error;
    }
  }
  return current && current.sampleRate <= MAX_BROWSER_RATE ? current : new AudioContext();
}
