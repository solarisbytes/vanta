export type ChartPoint = readonly [number, number];

function coordinate(value: number): string {
  return value.toFixed(2);
}

function linePath(points: readonly ChartPoint[]): string {
  if (points.length === 0) return "";
  const [first, ...rest] = points;
  return `M${coordinate(first[0])},${coordinate(first[1])}${rest
    .map(([x, y]) => ` L${coordinate(x)},${coordinate(y)}`)
    .join("")}`;
}

/**
 * Monotone cubic interpolation (Fritsch–Carlson): smooth between samples
 * without overshooting them, so peaks and troughs still represent the
 * measured values rather than invented extremes.
 */
export function buildMonotoneCurvePath(points: readonly ChartPoint[]): string {
  if (points.length < 3) return linePath(points);

  const count = points.length;
  const secants: number[] = [];
  for (let index = 0; index < count - 1; index += 1) {
    secants.push(
      (points[index + 1][1] - points[index][1]) / (points[index + 1][0] - points[index][0])
    );
  }

  const tangents = new Array<number>(count).fill(0);
  tangents[0] = secants[0];
  tangents[count - 1] = secants[count - 2];
  for (let index = 1; index < count - 1; index += 1) {
    const previous = secants[index - 1];
    const next = secants[index];
    if (previous * next <= 0) {
      tangents[index] = 0;
      continue;
    }
    const dxPrevious = points[index][0] - points[index - 1][0];
    const dxNext = points[index + 1][0] - points[index][0];
    const weightPrevious = 2 * dxNext + dxPrevious;
    const weightNext = dxNext + 2 * dxPrevious;
    tangents[index] =
      (weightPrevious + weightNext) / (weightPrevious / previous + weightNext / next);
  }

  // Clamp the endpoint tangents to the monotonicity region.
  for (let index = 0; index < count - 1; index += 1) {
    const secant = secants[index];
    if (secant === 0) {
      tangents[index] = 0;
      tangents[index + 1] = 0;
      continue;
    }
    const startRatio = tangents[index] / secant;
    const endRatio = tangents[index + 1] / secant;
    const magnitude = startRatio * startRatio + endRatio * endRatio;
    if (magnitude > 9) {
      const scale = 3 / Math.sqrt(magnitude);
      tangents[index] = scale * startRatio * secant;
      tangents[index + 1] = scale * endRatio * secant;
    }
  }

  let path = `M${coordinate(points[0][0])},${coordinate(points[0][1])}`;
  for (let index = 0; index < count - 1; index += 1) {
    const [startX, startY] = points[index];
    const [endX, endY] = points[index + 1];
    const handle = (endX - startX) / 3;
    path += [
      ` C${coordinate(startX + handle)},${coordinate(startY + tangents[index] * handle)}`,
      `${coordinate(endX - handle)},${coordinate(endY - tangents[index + 1] * handle)}`,
      `${coordinate(endX)},${coordinate(endY)}`,
    ].join(" ");
  }
  return path;
}

export function buildMonotoneAreaPath(points: readonly ChartPoint[], baseline: number): string {
  if (points.length === 0) return "";
  const first = points[0];
  const last = points[points.length - 1];
  return `${buildMonotoneCurvePath(points)} L${coordinate(last[0])},${coordinate(baseline)} L${coordinate(first[0])},${coordinate(baseline)} Z`;
}
