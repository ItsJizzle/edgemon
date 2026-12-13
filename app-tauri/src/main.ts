// The page inside the Tauri window. Opened in a normal browser, it runs on fake
// data so the look can be checked without building anything.

interface View {
  edge: string;
  vertical: boolean;
  pinned: boolean;
  reserve: boolean;
  thickness: number;
  load: number;
}

interface TauriGlobal {
  core: { invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> };
  webviewWindow: {
    getCurrentWebviewWindow(): {
      listen<T>(event: string, handler: (event: { payload: T }) => void): Promise<unknown>;
    };
  };
}

const tauri = (window as { __TAURI__?: TauriGlobal }).__TAURI__;

const element = <T extends Element>(selector: string): T => {
  const found = document.querySelector<T>(selector);
  if (!found) throw new Error(`missing ${selector}`);
  return found;
};

const strip = element<HTMLElement>("#strip");
const fill = element<SVGPathElement>("#fill");
const value = element<SVGTextElement>("#value");
const pin = element<HTMLButtonElement>("#pin");
const reserve = element<HTMLButtonElement>("#reserve");

/** Purple at 0 %, pink at 100 %, the same blend as the native build. */
function blend(share: number): string {
  const mix = (a: number, b: number) => Math.round(a + (b - a) * share);
  return `rgb(${mix(0xa8, 0xec)}, ${mix(0x55, 0x48)}, ${mix(0xf7, 0x99)})`;
}

function showLoad(load: number): void {
  const share = Math.min(Math.max(load / 100, 0), 1);
  fill.style.strokeDasharray = `${share * 100} 100`;
  fill.style.stroke = blend(share);
  value.textContent = `${Math.round(load)}%`;
}

function showState(view: View): void {
  strip.className = view.vertical ? "vertical" : "horizontal";
  document.documentElement.style.setProperty("--size", `${view.thickness}px`);
  pin.textContent = view.pinned ? "Pinned" : "Float";
  reserve.textContent = view.reserve ? "Space on" : "Space off";
  showLoad(view.load);
}

if (tauri) {
  const current = tauri.webviewWindow.getCurrentWebviewWindow();
  void current.listen<number>("load", (event) => showLoad(event.payload));
  void tauri.core.invoke<View>("get_state").then(showState);
  for (const button of document.querySelectorAll<HTMLButtonElement>("button")) {
    button.addEventListener("click", () => {
      void tauri.core.invoke("act", { name: button.dataset.command });
    });
  }
} else {
  // Preview: add ?edge=top or ?size=140 to the address to try layouts.
  const query = new URLSearchParams(location.search);
  const edge = query.get("edge") ?? "right";
  const view: View = {
    edge,
    vertical: edge === "left" || edge === "right",
    pinned: true,
    reserve: false,
    thickness: Number(query.get("size") ?? 96),
    load: 37,
  };
  showState(view);
  let step = 0;
  setInterval(() => {
    step += 0.35;
    showLoad(50 + 45 * Math.sin(step));
  }, 1000);
}
