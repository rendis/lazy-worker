/** Panel limits in the units displayed to the user. The editor stores sizes in pixels. */
export function sizeRange(tool: string): [number, number, number] {
  switch (tool) {
    case "arrow":
    case "shape": return [0.05, 10, 0.01];
    case "focus": return [40, 400, 5];
    case "eraser": return [2, 100, 1];
    default: return [0.2, 80, 0.1];
  }
}

export function toolSize(tool: string, pixels: number, key?: "[" | "]") {
  const [min, max, step] = sizeRange(tool);
  const mm = tool === "arrow" || tool === "shape";
  const value = mm ? (pixels * 25.4) / 96 : pixels;
  // Move at least one slider step, even at its smallest setting.
  const next = key === "[" ? Math.min(value - step, value * 0.8)
    : key === "]" ? Math.max(value + step, value * 1.25) : value;
  const rounded = key ? Number((Math.round(next / step) * step).toFixed(2)) : next;
  const display = Math.max(min, Math.min(max, rounded));
  return {
    pixels: !key && display === value ? pixels : mm ? (display * 96) / 25.4 : display,
    label: display + (mm ? " mm" : " px"),
  };
}
