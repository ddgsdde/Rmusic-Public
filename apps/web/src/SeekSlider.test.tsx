// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SeekSlider } from "./SeekSlider";

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const seek = vi.fn();

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  seek.mockClear();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(() => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
});

async function render(position: number) {
  await act(() => root.render(<SeekSlider position={position} duration={200} disabled={false} seek={seek}/>));
  return host.querySelector("input")!;
}

async function point(input: HTMLInputElement, type: string) {
  await act(() => input.dispatchEvent(new MouseEvent(type, { bubbles: true, button: 0 })));
}

async function change(input: HTMLInputElement, position: number) {
  await act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, String(position));
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

it("previews a drag through incoming progress updates and seeks once on release", async () => {
  const input = await render(10);
  await point(input, "pointerdown");
  await change(input, 40);
  await change(input, 65);
  await render(11);
  expect(input.valueAsNumber).toBe(65);
  expect(seek).not.toHaveBeenCalled();
  await point(input, "pointerup");
  expect(seek.mock.calls).toEqual([[65]]);
});

it("discards a canceled drag and sends non-pointer changes immediately", async () => {
  const input = await render(10);
  await point(input, "pointerdown");
  await change(input, 40);
  await point(input, "pointercancel");
  await point(input, "pointerup");
  expect(input.valueAsNumber).toBe(10);
  expect(seek).not.toHaveBeenCalled();
  await change(input, 11);
  expect(seek.mock.calls).toEqual([[11]]);
});
