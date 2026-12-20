import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { MouseEvent, ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { Activity, ChevronDown, ChevronUp, X } from "lucide-react";
import {
  Button,
  EmptyState,
  Icon,
  InlineAlert,
  Num,
  TextButton,
  UnstyledButton,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import {
  buildFlowModel,
  connectionsForFlowNode,
  flowLaneId,
  flowRouteForConnection,
  highlightForFlowNode,
  highlightForFlowRoute,
  type FlowHighlight,
  type FlowModel,
} from "@/lib/connectionFlow";
import { formatBytes, formatRelativeTime, formatSpeed } from "@/lib/format";
import type { ConnectionItem, FindProcessMode } from "@/types/vanta";

const FLOW_MIN_WIDTH = 860;
const FLOW_BASE_HEIGHT = 240;
const FLOW_CARD_HEIGHT = 54;
const FLOW_RULE_HEIGHT = 42;
// Fixed column pitch: positions never depend on how many nodes exist or on
// live rates, so cards do not re-center/reshuffle on every snapshot.
const FLOW_INGRESS_GAP = 20;
const FLOW_RULE_GAP = 10;
const FLOW_EGRESS_GAP = 16;

const MINI_HOP_HEIGHT = 32;
const MINI_WIDTH = 40;
const MINI_RAIL_DOWN_X = 13;
const MINI_RAIL_UP_X = 27;
const MINI_RAIL_MID_X = 20;

const NODE_CARD_CLASS =
  "absolute flex flex-col justify-center gap-1 rounded-lg border border-line bg-card px-2 text-left transition-colors hover:border-line-strong hover:bg-elevated";

interface Point {
  x: number;
  y: number;
}

interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

interface FlowSampler {
  at: (progress: number) => Point;
}

interface FlowLane {
  id: string;
  /** Node a click on this lane selects. */
  nodeKey: string;
  down: number;
  up: number;
  strokeWidth: number;
  dashed: boolean;
  p0: Point;
  c1: Point;
  c2: Point;
  p3: Point;
  sampler: FlowSampler;
  /** Pre-sampled path points for cheap hover/click hit-testing. */
  samples: Point[];
  kicker: string;
  title: string;
}

interface FlowLayout {
  width: number;
  height: number;
  hub: Rect;
  boxes: Map<string, Rect>;
  lanes: FlowLane[];
  labels: Record<"ingress" | "hub" | "rules" | "egress", Point>;
}

interface LaneGeometry {
  sampler: FlowSampler;
  samples: Point[];
}

/** Reused across snapshots so unchanged lane endpoints keep their samplers. */
type LaneGeometryCache = Map<string, LaneGeometry>;

interface FlowNodeView {
  key: string;
  column: "ingress" | "rule" | "egress";
  title: string;
  meta: string;
  ruleType: string;
  rulePayload: string;
  down: number;
  up: number;
  count: number;
  ariaLabel: string;
}

interface FlowViews {
  ingress: FlowNodeView[];
  rules: FlowNodeView[];
  egress: FlowNodeView[];
  byKey: Map<string, FlowNodeView>;
}

interface FlowColors {
  accent: string;
  pipe: string;
  dotUp: string;
  bg: string;
}

interface MiniChainState {
  stations: number;
  dashed: boolean;
}

const DEFAULT_FLOW_COLORS: FlowColors = {
  accent: "#007aff",
  pipe: "rgba(127, 127, 127, 0.28)",
  dotUp: "#71717a",
  bg: "#16171a",
};

const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));

function connectionRuleLabel(conn: ConnectionItem): string {
  const type = (conn.rule ?? "").trim() || "MATCH";
  const payload = (conn.rulePayload ?? "").trim();
  return payload ? `${type},${payload}` : type;
}

type FlowColumn = "ingress" | "rule" | "egress";

function flowColumnLabel(column: FlowColumn, t: TFunction): string {
  if (column === "ingress") return t("connections.flow.columns.ingress");
  if (column === "rule") return t("connections.flow.columns.rules");
  return t("connections.flow.columns.egress");
}

/** Rule titles use the monospace face; ingress/egress titles use the sans face. */
function FlowNodeTitle({
  column,
  title,
  className,
}: {
  column: FlowColumn;
  title: string;
  className?: string;
}) {
  if (column === "rule") {
    return <Num className={className}>{title}</Num>;
  }
  return <span className={className}>{title}</span>;
}

/** Expanded dock shell shared by the idle / node-list / connection views. */
function DockShell({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section
      aria-label={label}
      className="flex h-44 shrink-0 flex-col rounded-md border border-line bg-card"
    >
      {children}
    </section>
  );
}

// ── View model (localised labels) ──────────────────────────────────────────
function buildViews(model: FlowModel, t: TFunction): FlowViews {
  const connectionCount = (count: number) => t("connections.flow.connectionCount", { count });
  const makeView = (
    node: { key: string; down: number; up: number; count: number },
    column: FlowColumn,
    title: string,
    meta: string,
    rule: { ruleType: string; rulePayload: string } = { ruleType: "", rulePayload: "" }
  ): FlowNodeView => ({
    key: node.key,
    column,
    title,
    meta,
    ruleType: rule.ruleType,
    rulePayload: rule.rulePayload,
    down: node.down,
    up: node.up,
    count: node.count,
    ariaLabel: t("connections.flow.nodeAria", {
      name: title,
      down: formatSpeed(node.down),
      up: formatSpeed(node.up),
    }),
  });

  const egress = model.egress.map((node) =>
    makeView(node, "egress", node.nodeName, connectionCount(node.count))
  );

  const ingress = model.ingress.map((node) =>
    makeView(
      node,
      "ingress",
      node.kind === "process" ? node.process : t("connections.flow.unknownProcess"),
      connectionCount(node.count)
    )
  );

  const rules = model.rules.map((node) =>
    makeView(
      node,
      "rule",
      node.rulePayload ? `${node.ruleType},${node.rulePayload}` : node.ruleType,
      "",
      { ruleType: node.ruleType, rulePayload: node.rulePayload || "—" }
    )
  );

  const byKey = new Map<string, FlowNodeView>();
  for (const view of [...ingress, ...rules, ...egress]) byKey.set(view.key, view);
  return { ingress, rules, egress, byKey };
}

// ── Geometry ───────────────────────────────────────────────────────────────
function bezier(p0: Point, c1: Point, c2: Point, p3: Point, t: number): Point {
  const u = 1 - t;
  const a = u * u * u;
  const b = 3 * u * u * t;
  const c = 3 * u * t * t;
  const d = t * t * t;
  return {
    x: a * p0.x + b * c1.x + c * c2.x + d * p3.x,
    y: a * p0.y + b * c1.y + c * c2.y + d * p3.y,
  };
}

function makeSampler(p0: Point, c1: Point, c2: Point, p3: Point): FlowSampler {
  const segments = 48;
  const points: Array<{ x: number; y: number; length: number }> = [];
  let length = 0;
  let previous = p0;
  for (let index = 0; index <= segments; index += 1) {
    const point = bezier(p0, c1, c2, p3, index / segments);
    if (index > 0) length += Math.hypot(point.x - previous.x, point.y - previous.y);
    points.push({ x: point.x, y: point.y, length });
    previous = point;
  }
  return {
    at(progress) {
      const target = clamp(progress, 0, 1) * length;
      let low = 0;
      let high = segments;
      while (low < high) {
        const mid = (low + high) >> 1;
        if (points[mid].length < target) low = mid + 1;
        else high = mid;
      }
      const index = Math.max(1, low);
      const a = points[index - 1];
      const b = points[index];
      const fraction = b.length > a.length ? (target - a.length) / (b.length - a.length) : 0;
      return {
        x: a.x + (b.x - a.x) * fraction,
        y: a.y + (b.y - a.y) * fraction,
      };
    },
  };
}

function buildFlowLayout(
  views: FlowViews,
  model: FlowModel,
  width: number,
  height: number,
  t: TFunction,
  geometryCache?: LaneGeometryCache
): FlowLayout {
  const padX = clamp(width * 0.02, 12, 28);
  const cardW = clamp(width * 0.2, 160, 236);
  const hubW = clamp(width * 0.105, 86, 132);
  const ruleW = clamp(width * 0.22, 208, 256);
  const egressW = clamp(width * 0.26, 200, 280);
  const leftX = padX;
  const leftRight = leftX + cardW;
  const rightX = width - padX - egressW;
  const free = Math.max(0, rightX - leftRight - hubW - ruleW);
  const hubX = leftRight + free * 0.33;
  const rulesX = hubX + hubW + free * 0.25;

  const hubH = clamp(height * 0.42, 176, 280);
  const hubY = (height - hubH) / 2;

  const boxes = new Map<string, Rect>();
  const centerY = new Map<string, number>();

  const placeColumn = (
    items: FlowNodeView[],
    x: number,
    itemWidth: number,
    itemHeight: number,
    gap: number
  ) => {
    const count = items.length;
    if (count === 0) return;
    const available = Math.max(itemHeight, height - 34);
    const total = count * itemHeight + Math.max(0, count - 1) * gap;
    const startY = 26 + Math.max(0, (available - total) / 2);
    items.forEach((item, index) => {
      const rect: Rect = {
        x,
        y: startY + index * (itemHeight + gap),
        width: itemWidth,
        height: itemHeight,
      };
      boxes.set(item.key, rect);
      centerY.set(item.key, rect.y + itemHeight / 2);
    });
  };

  placeColumn(views.ingress, leftX, cardW, FLOW_CARD_HEIGHT, FLOW_INGRESS_GAP);
  placeColumn(views.rules, rulesX, ruleW, FLOW_RULE_HEIGHT, FLOW_RULE_GAP);
  placeColumn(views.egress, rightX, egressW, FLOW_CARD_HEIGHT, FLOW_EGRESS_GAP);

  const hub: Rect = { x: hubX, y: hubY, width: hubW, height: hubH };
  const hubAnchorY = (index: number, count: number) => {
    const margin = Math.min(22, hubH * 0.16);
    return hubY + margin + ((hubH - 2 * margin) * (index + 0.5)) / Math.max(1, count);
  };

  const ruleNodeByKey = new Map(model.rules.map((rule) => [rule.key, rule]));
  const egressNodeByKey = new Map(model.egress.map((node) => [node.key, node]));
  const lanes: FlowLane[] = [];
  if (geometryCache && geometryCache.size > 512) geometryCache.clear();

  const addLane = (
    id: string,
    nodeKey: string,
    rate: { down: number; up: number },
    p0: Point,
    p3: Point,
    kicker: string,
    title: string,
    dashed: boolean
  ) => {
    const dx = p3.x - p0.x;
    const c1: Point = { x: p0.x + dx * 0.52, y: p0.y };
    const c2: Point = { x: p3.x - dx * 0.52, y: p3.y };
    const geometryKey = `${p0.x},${p0.y},${p3.x},${p3.y}`;
    let geometry = geometryCache?.get(geometryKey);
    if (!geometry) {
      const sampler = makeSampler(p0, c1, c2, p3);
      geometry = {
        sampler,
        samples: Array.from({ length: 25 }, (_, step) => sampler.at(step / 24)),
      };
      geometryCache?.set(geometryKey, geometry);
    }
    lanes.push({
      id,
      nodeKey,
      down: rate.down,
      up: rate.up,
      strokeWidth: strokeWidthForRate(rate.down, rate.up),
      dashed,
      p0,
      c1,
      c2,
      p3,
      sampler: geometry.sampler,
      samples: geometry.samples,
      kicker,
      title,
    });
  };

  views.ingress.forEach((view, index) => {
    addLane(
      flowLaneId.ingress(view.key),
      view.key,
      { down: view.down, up: view.up },
      { x: leftRight, y: centerY.get(view.key) ?? height / 2 },
      { x: hubX, y: hubAnchorY(index, views.ingress.length) },
      t("connections.flow.columns.ingress"),
      view.title,
      false
    );
  });

  views.rules.forEach((view, index) => {
    const rule = ruleNodeByKey.get(view.key);
    if (!rule) return;
    const egressNode = egressNodeByKey.get(rule.egressKey);
    const egressView = views.byKey.get(rule.egressKey);
    const dashed = (egressNode?.nodeName ?? "").toUpperCase().startsWith("REJECT");
    const targetTitle = egressView?.title ?? "";
    addLane(
      flowLaneId.hubRule(view.key),
      view.key,
      { down: view.down, up: view.up },
      { x: hubX + hubW, y: hubAnchorY(index, views.rules.length) },
      { x: rulesX, y: centerY.get(view.key) ?? height / 2 },
      t("connections.flow.columns.rules"),
      view.title,
      dashed
    );
    addLane(
      flowLaneId.ruleEgress(view.key),
      view.key,
      { down: view.down, up: view.up },
      { x: rulesX + ruleW, y: centerY.get(view.key) ?? height / 2 },
      { x: rightX, y: centerY.get(rule.egressKey) ?? height / 2 },
      t("connections.flow.ruleEgressKicker"),
      targetTitle ? `${view.title} → ${targetTitle}` : view.title,
      dashed
    );
  });

  return {
    width,
    height,
    hub,
    boxes,
    lanes,
    labels: {
      ingress: { x: leftX, y: 8 },
      hub: { x: hubX, y: 8 },
      rules: { x: rulesX, y: 8 },
      egress: { x: rightX, y: 8 },
    },
  };
}

// ── Canvas painting ────────────────────────────────────────────────────────
function safeContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D | null {
  try {
    return canvas.getContext("2d");
  } catch {
    return null;
  }
}

function readFlowColors(): FlowColors {
  const styles = getComputedStyle(document.documentElement);
  const read = (name: string, fallback: string) => styles.getPropertyValue(name).trim() || fallback;
  return {
    accent: read("--accent", DEFAULT_FLOW_COLORS.accent),
    pipe: read("--border-strong", DEFAULT_FLOW_COLORS.pipe),
    dotUp: read("--text-secondary", DEFAULT_FLOW_COLORS.dotUp),
    bg: read("--surface-card", DEFAULT_FLOW_COLORS.bg),
  };
}

// Rates arrive once per second (per-connection deltas are bursty), so dot
// density/size are eased toward each new snapshot instead of snapping: a
// whole-number + fractional-alpha density keeps the flow reading as continuous.
const FLOW_RATE_TAU = 0.45;
const FLOW_MAX_DENSITY = 6;

interface SmoothedRate {
  down: number;
  up: number;
}

/** One entry per visible lane (plus the dock mini chain), reused in place. */
type RateCache = Map<string, SmoothedRate>;

/** dtSec = Infinity (reduced motion / first frame) snaps to the target value. */
function rateEaseFactor(dtSec: number): number {
  return dtSec > 0 ? 1 - Math.exp(-dtSec / FLOW_RATE_TAU) : 0;
}

/** Rate-cache key for the dock's mini chain (one entry per selected connection). */
const miniRateKey = (connId: string) => `mini:${connId}`;

function smoothRate(
  cache: RateCache,
  key: string,
  down: number,
  up: number,
  factor: number
): SmoothedRate {
  const existing = cache.get(key);
  if (!existing) {
    const created: SmoothedRate = { down, up };
    cache.set(key, created);
    return created;
  }
  existing.down += (down - existing.down) * factor;
  existing.up += (up - existing.up) * factor;
  return existing;
}

function strokeWidthForRate(down: number, up: number): number {
  const combined = Math.max(0, down) + Math.max(0, up);
  return combined <= 0 ? 1.2 : 1.2 + Math.min(3.4, Math.sqrt(combined / 1e6) * 2.2);
}

function particleDensity(rate: number): number {
  if (rate <= 0) return 0;
  return Math.min(FLOW_MAX_DENSITY, 0.6 + Math.sqrt(rate / 1e6) * 3);
}

function paintLanePackets(
  ctx: CanvasRenderingContext2D,
  sampler: FlowSampler,
  timeSec: number,
  rate: number,
  direction: 1 | -1,
  speed: number,
  radius: number,
  color: string,
  alpha: number
) {
  const density = particleDensity(rate);
  if (density <= 0) return;
  const full = Math.floor(density);
  const total = Math.ceil(density);
  ctx.save();
  ctx.fillStyle = color;
  for (let index = 0; index < total; index += 1) {
    const dotAlpha = index < full ? 1 : density - full;
    if (dotAlpha <= 0) continue;
    ctx.globalAlpha = alpha * dotAlpha;
    const wrapped = (((index * 0.6180339887 + direction * speed * timeSec) % 1) + 1) % 1;
    const point = sampler.at(wrapped);
    ctx.beginPath();
    ctx.arc(point.x, point.y, radius, 0, Math.PI * 2);
    ctx.fill();
  }
  ctx.restore();
}

function paintRailPackets(
  ctx: CanvasRenderingContext2D,
  x: number,
  y0: number,
  span: number,
  timeSec: number,
  rate: number,
  direction: 1 | -1,
  speed: number,
  radius: number,
  color: string
) {
  const density = particleDensity(rate);
  if (density <= 0) return;
  const full = Math.floor(density);
  const total = Math.ceil(density);
  ctx.save();
  ctx.fillStyle = color;
  for (let index = 0; index < total; index += 1) {
    const dotAlpha = index < full ? 1 : density - full;
    if (dotAlpha <= 0) continue;
    ctx.globalAlpha = dotAlpha;
    const wrapped = (((index * 0.6180339887 + direction * speed * timeSec) % 1) + 1) % 1;
    ctx.beginPath();
    ctx.arc(x, y0 + wrapped * span, radius, 0, Math.PI * 2);
    ctx.fill();
  }
  ctx.restore();
}

// Callers clear the canvas and apply the stage→viewport transform first; this
// paints everything in stage coordinates without per-frame allocations.
function drawFlow(
  ctx: CanvasRenderingContext2D,
  layout: FlowLayout,
  colors: FlowColors,
  highlight: FlowHighlight | null,
  timeSec: number,
  rates: RateCache,
  easeFactor: number
) {
  const hasHighlight = highlight != null;

  for (const lane of layout.lanes) {
    const related = !highlight || highlight.lanes.has(lane.id);
    const laneRate = lane.dashed
      ? null
      : smoothRate(rates, lane.id, lane.down, lane.up, easeFactor);
    const strokeWidth = laneRate
      ? strokeWidthForRate(laneRate.down, laneRate.up)
      : lane.strokeWidth;
    ctx.save();
    ctx.globalAlpha = hasHighlight && !related ? 0.16 : 1;
    ctx.beginPath();
    ctx.moveTo(lane.p0.x, lane.p0.y);
    ctx.bezierCurveTo(lane.c1.x, lane.c1.y, lane.c2.x, lane.c2.y, lane.p3.x, lane.p3.y);
    ctx.lineCap = "round";
    if (lane.dashed) {
      ctx.setLineDash([5, 6]);
      ctx.lineWidth = 1.4;
      ctx.strokeStyle = colors.pipe;
    } else if (hasHighlight && related) {
      ctx.setLineDash([]);
      ctx.lineWidth = strokeWidth + 0.6;
      ctx.globalAlpha = 0.85;
      ctx.strokeStyle = colors.accent;
    } else {
      ctx.setLineDash([]);
      ctx.lineWidth = strokeWidth;
      ctx.strokeStyle = colors.pipe;
    }
    ctx.stroke();
    ctx.restore();
  }

  for (const lane of layout.lanes) {
    if (lane.dashed) continue;
    const laneRate = rates.get(lane.id);
    if (!laneRate) continue;
    const related = !highlight || highlight.lanes.has(lane.id);
    const baseAlpha = hasHighlight && !related ? 0.14 : 1;
    const strokeWidth = strokeWidthForRate(laneRate.down, laneRate.up);
    const downloadRadius = 1.9 + Math.min(1.6, strokeWidth * 0.28);
    const uploadRadius = 1.4 + Math.min(1.2, strokeWidth * 0.2);
    // Fixed per-direction speeds keep the phase continuous while rates change;
    // density (eased, fractional) is what reacts to bandwidth.
    paintLanePackets(
      ctx,
      lane.sampler,
      timeSec,
      laneRate.down,
      -1,
      0.42,
      downloadRadius,
      colors.accent,
      baseAlpha
    );
    paintLanePackets(
      ctx,
      lane.sampler,
      timeSec,
      laneRate.up,
      1,
      0.34,
      uploadRadius,
      colors.dotUp,
      baseAlpha
    );
  }
}

function pickLane(layout: FlowLayout, x: number, y: number): FlowLane | null {
  let best: FlowLane | null = null;
  let bestDistance = 10;
  for (const lane of layout.lanes) {
    for (const point of lane.samples) {
      const distance = Math.hypot(point.x - x, point.y - y);
      if (distance < bestDistance) {
        bestDistance = distance;
        best = lane;
      }
    }
  }
  return best;
}

function miniStadium(
  ctx: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  width: number,
  height: number
) {
  const radius = height / 2;
  const left = cx - width / 2;
  const right = cx + width / 2;
  ctx.beginPath();
  ctx.moveTo(left + radius, cy - radius);
  ctx.lineTo(right - radius, cy - radius);
  ctx.arc(right - radius, cy, radius, -Math.PI / 2, Math.PI / 2);
  ctx.lineTo(left + radius, cy + radius);
  ctx.arc(left + radius, cy, radius, Math.PI / 2, -Math.PI / 2);
  ctx.closePath();
}

function drawMiniChain(
  ctx: CanvasRenderingContext2D,
  state: MiniChainState,
  colors: FlowColors,
  timeSec: number,
  down: number,
  up: number,
  rates: RateCache,
  easeFactor: number,
  rateKey: string
) {
  const { stations, dashed } = state;
  const hops = Math.max(1, stations - 1);
  const height = stations * MINI_HOP_HEIGHT;
  const y0 = MINI_HOP_HEIGHT / 2;
  const y1 = y0 + hops * MINI_HOP_HEIGHT;
  const span = hops * MINI_HOP_HEIGHT;
  const rate = smoothRate(rates, rateKey, down, up, easeFactor);
  const downRate = rate.down;
  const upRate = rate.up;
  ctx.clearRect(0, 0, MINI_WIDTH, height);

  ctx.save();
  ctx.lineCap = "round";
  ctx.lineWidth = dashed ? 1.3 : 1.5 + Math.min(1.8, Math.sqrt((downRate + upRate) / 1e6) * 1.1);
  if (dashed) ctx.setLineDash([4, 4]);
  ctx.strokeStyle = colors.pipe;
  for (const x of [MINI_RAIL_DOWN_X, MINI_RAIL_UP_X]) {
    ctx.beginPath();
    ctx.moveTo(x, y0);
    ctx.lineTo(x, y1);
    ctx.stroke();
  }
  ctx.restore();

  if (!dashed) {
    paintRailPackets(
      ctx,
      MINI_RAIL_DOWN_X,
      y0,
      span,
      timeSec,
      downRate,
      -1,
      0.42,
      2.1,
      colors.accent
    );
    paintRailPackets(ctx, MINI_RAIL_UP_X, y0, span, timeSec, upRate, 1, 0.34, 1.7, colors.dotUp);
  }

  for (let index = 0; index < stations; index += 1) {
    const cy = y0 + index * MINI_HOP_HEIGHT;
    miniStadium(ctx, MINI_RAIL_MID_X, cy, 28, 11);
    ctx.fillStyle = colors.bg;
    ctx.fill();
    ctx.lineWidth = 1.3;
    ctx.strokeStyle = index === stations - 1 && !dashed ? colors.accent : colors.pipe;
    ctx.stroke();
  }
}

// ── Card body ──────────────────────────────────────────────────────────────
function FlowCardBody({ view }: { view: FlowNodeView }) {
  if (view.column === "rule") {
    return (
      <>
        <span className="flex items-baseline justify-between gap-1.5">
          <Num className="min-w-0 truncate text-caption text-fg-muted">{view.ruleType}</Num>
          <Num className="shrink-0 text-caption text-fg-secondary">
            <span className="text-accent">↓</span> {formatSpeed(view.down)}
          </Num>
        </span>
        <span className="flex items-baseline justify-between gap-1.5">
          <Num className="min-w-0 truncate text-xs text-fg">{view.rulePayload}</Num>
          <Num className="shrink-0 text-caption text-fg-muted">↑ {formatSpeed(view.up)}</Num>
        </span>
      </>
    );
  }
  return (
    <>
      <span className="flex items-baseline justify-between gap-1.5">
        <span className="min-w-0 truncate text-xs font-medium text-fg">{view.title}</span>
        <Num className="shrink-0 text-caption text-fg-secondary">
          <span className="text-accent">↓</span> {formatSpeed(view.down)}
        </Num>
      </span>
      <span className="flex items-baseline justify-between gap-1.5">
        <span className="min-w-0 truncate text-caption text-fg-muted">{view.meta}</span>
        <Num className="shrink-0 text-caption text-fg-muted">↑ {formatSpeed(view.up)}</Num>
      </span>
    </>
  );
}

// ── Component ──────────────────────────────────────────────────────────────
export function ConnectionFlow({
  connections,
  findProcessMode,
  onOpenSettings,
  onOpenConnectionDetail,
  onCloseConnection,
}: {
  connections: ConnectionItem[];
  findProcessMode: FindProcessMode;
  onOpenSettings: () => void;
  onOpenConnectionDetail: (conn: ConnectionItem) => void;
  onCloseConnection: (conn: ConnectionItem) => void;
}) {
  const { t } = useTranslation();
  // Feed the last committed model back in so column membership keeps sticky
  // while live rates fluctuate between snapshots. The ref is only updated
  // after commit, keeping render side-effect free (StrictMode/concurrent safe).
  const previousModelRef = useRef<FlowModel | null>(null);
  const model = useMemo(() => buildFlowModel(connections, previousModelRef.current), [connections]);
  useEffect(() => {
    previousModelRef.current = model;
  }, [model]);
  const views = useMemo(() => buildViews(model, t), [model, t]);

  const [metrics, setMetrics] = useState({
    layoutWidth: 0,
    layoutHeight: 0,
    viewportWidth: 0,
    viewportHeight: 0,
  });
  const [hoverKey, setHoverKey] = useState<string | null>(null);
  const [selectedNodeKey, setSelectedNodeKey] = useState<string | null>(null);
  const [selectedConnId, setSelectedConnId] = useState<string | null>(null);
  // Start collapsed so the flow diagram gets the full height; selecting a
  // node or connection expands the dock on demand.
  const [dockCollapsed, setDockCollapsed] = useState(true);
  const [laneTip, setLaneTip] = useState<{ laneId: string; x: number; y: number } | null>(null);

  const stageRef = useRef<HTMLDivElement | null>(null);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const dprRef = useRef(1);
  const geometryCacheRef = useRef<LaneGeometryCache>(new Map());
  const rateCacheRef = useRef<RateCache>(new Map());
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const miniCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const miniStateRef = useRef<MiniChainState | null>(null);

  const hasConnections = model.activeCount > 0;
  const selectedRoute = useMemo(
    () => (selectedConnId ? flowRouteForConnection(model, selectedConnId) : null),
    [model, selectedConnId]
  );
  const selectedConn = selectedRoute?.conn ?? null;
  const selectedNodeView = selectedNodeKey ? (views.byKey.get(selectedNodeKey) ?? null) : null;
  const selectedNodeRows = useMemo(
    () => (selectedNodeKey ? connectionsForFlowNode(model, selectedNodeKey) : []),
    [model, selectedNodeKey]
  );

  const highlight = useMemo(() => {
    if (hoverKey) return highlightForFlowNode(model, hoverKey);
    if (selectedRoute) return highlightForFlowRoute(selectedRoute);
    if (selectedNodeKey) return highlightForFlowNode(model, selectedNodeKey);
    return null;
  }, [model, hoverKey, selectedRoute, selectedNodeKey]);

  const layout = useMemo(() => {
    if (!hasConnections || metrics.layoutWidth <= 0 || metrics.layoutHeight <= 0) return null;
    return buildFlowLayout(
      views,
      model,
      metrics.layoutWidth,
      metrics.layoutHeight,
      t,
      geometryCacheRef.current
    );
  }, [hasConnections, views, model, metrics, t]);

  // Grow the stage just enough for the tallest column so extra nodes scroll
  // instead of drawing over the dock.
  const columnHeight = (count: number, itemHeight: number, gap: number) =>
    count === 0 ? 0 : count * itemHeight + (count - 1) * gap;
  const stageMinHeight = Math.max(
    FLOW_BASE_HEIGHT,
    40 +
      Math.max(
        columnHeight(views.ingress.length, FLOW_CARD_HEIGHT, FLOW_INGRESS_GAP),
        columnHeight(views.rules.length, FLOW_RULE_HEIGHT, FLOW_RULE_GAP),
        columnHeight(views.egress.length, FLOW_CARD_HEIGHT, FLOW_EGRESS_GAP)
      )
  );

  const selectedChainsKey = selectedConn ? JSON.stringify(selectedConn.chains) : "";
  const selectedBlocked = selectedConn
    ? (selectedConn.chains[0] ?? "").toUpperCase().startsWith("REJECT")
    : false;
  const ingressTitle = selectedRoute
    ? (views.byKey.get(selectedRoute.ingressKey)?.title ?? "—")
    : "";
  const ruleTitle = selectedRoute ? (views.byKey.get(selectedRoute.ruleKey)?.title ?? "—") : "";
  const egressTitle = selectedRoute ? (views.byKey.get(selectedRoute.egressKey)?.title ?? "—") : "";

  // Derived from primitives so the station list (and the mini canvas setup)
  // stays stable across snapshots instead of re-running every second.
  const stations = useMemo(() => {
    if (!selectedConnId) return [] as Array<{ label: string; sub: string }>;
    const list: Array<{ label: string; sub: string }> = [
      { label: ingressTitle, sub: t("connections.flow.columns.ingress") },
      { label: ruleTitle, sub: t("connections.flow.columns.rules") },
    ];
    const terminalSub = selectedBlocked
      ? t("connections.flow.hopBlocked")
      : t("connections.flow.hopNode");
    const chains: string[] = selectedChainsKey ? (JSON.parse(selectedChainsKey) as string[]) : [];
    if (chains.length === 0) {
      list.push({ label: egressTitle, sub: terminalSub });
      return list;
    }
    const reversed = chains.slice().reverse();
    reversed.forEach((name, index) => {
      const isLast = index === reversed.length - 1;
      list.push({ label: name, sub: isLast ? terminalSub : t("connections.flow.hopGroup") });
    });
    return list;
  }, [selectedConnId, selectedChainsKey, selectedBlocked, ingressTitle, ruleTitle, egressTitle, t]);
  const reduceMotion =
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  const layoutRef = useRef<FlowLayout | null>(layout);
  layoutRef.current = layout;
  const highlightRef = useRef<FlowHighlight | null>(highlight);
  highlightRef.current = highlight;
  const selectedConnRef = useRef<ConnectionItem | null>(selectedConn);
  selectedConnRef.current = selectedConn;
  const colorsRef = useRef<FlowColors>(DEFAULT_FLOW_COLORS);
  const lastDrawMsRef = useRef<number | null>(null);
  const rafRef = useRef<number | null>(null);

  const draw = useCallback(() => {
    const nowMs = performance.now();
    // Reduced motion keeps a frozen phase (time = 0) so re-draws never shift dots.
    const timeSec = reduceMotion ? 0 : nowMs / 1000;
    const previousMs = lastDrawMsRef.current;
    lastDrawMsRef.current = nowMs;
    // Reduced motion (and the first frame) snap to the snapshot rates; otherwise
    // ease them, clamping dt so a paused window resumes smoothly.
    const dtSec =
      reduceMotion || previousMs === null
        ? Number.POSITIVE_INFINITY
        : clamp((nowMs - previousMs) / 1000, 0, 0.1);
    const easeFactor = rateEaseFactor(dtSec);
    const colors = colorsRef.current;
    const canvas = canvasRef.current;
    const layoutNow = layoutRef.current;
    if (canvas && layoutNow) {
      const ctx = safeContext(canvas);
      if (ctx) {
        const dpr = dprRef.current;
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        ctx.clearRect(0, 0, canvas.width, canvas.height);
        // The canvas only covers the scroll viewport; offset stage coordinates
        // by the live scroll position so lanes stay aligned with the cards.
        const scrollLeft = scrollRef.current?.scrollLeft ?? 0;
        const scrollTop = scrollRef.current?.scrollTop ?? 0;
        ctx.setTransform(dpr, 0, 0, dpr, -scrollLeft * dpr, -scrollTop * dpr);
        drawFlow(
          ctx,
          layoutNow,
          colors,
          highlightRef.current,
          timeSec,
          rateCacheRef.current,
          easeFactor
        );
      }
    }
    const miniCanvas = miniCanvasRef.current;
    const miniState = miniStateRef.current;
    const miniConn = selectedConnRef.current;
    if (miniCanvas && miniState && miniConn) {
      const ctx = safeContext(miniCanvas);
      if (ctx) {
        drawMiniChain(
          ctx,
          miniState,
          colors,
          timeSec,
          miniConn.downloadSpeed,
          miniConn.uploadSpeed,
          rateCacheRef.current,
          easeFactor,
          miniRateKey(miniConn.id)
        );
      }
    }
  }, [reduceMotion]);

  // Measure the scroll viewport (canvas backing store) and the stage content
  // box (layout geometry) so tall expanded columns scroll over a small canvas.
  useLayoutEffect(() => {
    const scroll = scrollRef.current;
    const stage = stageRef.current;
    if (!scroll || !stage) return;
    const measure = () => {
      const rect = stage.getBoundingClientRect();
      const layoutWidth = Math.max(FLOW_MIN_WIDTH, Math.round(rect.width));
      const layoutHeight = Math.max(FLOW_BASE_HEIGHT, Math.round(rect.height));
      const viewportWidth = Math.max(1, Math.round(scroll.clientWidth));
      const viewportHeight = Math.max(1, Math.round(scroll.clientHeight));
      setMetrics((prev) =>
        prev.layoutWidth === layoutWidth &&
        prev.layoutHeight === layoutHeight &&
        prev.viewportWidth === viewportWidth &&
        prev.viewportHeight === viewportHeight
          ? prev
          : { layoutWidth, layoutHeight, viewportWidth, viewportHeight }
      );
    };
    measure();
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", measure);
      return () => window.removeEventListener("resize", measure);
    }
    const observer = new ResizeObserver(measure);
    observer.observe(stage);
    observer.observe(scroll);
    return () => observer.disconnect();
  }, []);

  // Size the canvas backing store for the scroll viewport and device pixel ratio.
  useLayoutEffect(() => {
    if (!hasConnections || metrics.viewportWidth <= 0 || metrics.viewportHeight <= 0) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dpr = window.devicePixelRatio || 1;
    dprRef.current = dpr;
    canvas.width = Math.round(metrics.viewportWidth * dpr);
    canvas.height = Math.round(metrics.viewportHeight * dpr);
    canvas.style.width = `${metrics.viewportWidth}px`;
    canvas.style.height = `${metrics.viewportHeight}px`;
    colorsRef.current = readFlowColors();
    draw();
  }, [hasConnections, metrics.viewportWidth, metrics.viewportHeight, draw]);

  // Size the dock mini-chain canvas whenever the selected connection's chain
  // structure changes (rates are read from the ref on every draw).
  useLayoutEffect(() => {
    const canvas = miniCanvasRef.current;
    if (!canvas || !selectedConnId || stations.length === 0) {
      miniStateRef.current = null;
      return;
    }
    const dpr = window.devicePixelRatio || 1;
    const width = MINI_WIDTH;
    const height = stations.length * MINI_HOP_HEIGHT;
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
    canvas.style.width = `${width}px`;
    canvas.style.height = `${height}px`;
    const ctx = safeContext(canvas);
    if (ctx) ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    miniStateRef.current = { stations: stations.length, dashed: selectedBlocked };
    draw();
  }, [selectedConnId, stations, selectedBlocked, dockCollapsed, draw]);

  // Theme switches flip the `dark` class on <html>; re-read canvas tokens then.
  useEffect(() => {
    if (typeof MutationObserver === "undefined") return;
    const observer = new MutationObserver(() => {
      colorsRef.current = readFlowColors();
      draw();
    });
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class"],
    });
    return () => observer.disconnect();
  }, [draw]);

  useEffect(() => {
    draw();
  }, [layout, highlight, draw]);

  useEffect(() => {
    if (reduceMotion || !hasConnections) return;
    let cancelled = false;
    const tick = () => {
      if (cancelled) return;
      if (!document.hidden) draw();
      rafRef.current = requestAnimationFrame(tick);
    };
    rafRef.current = requestAnimationFrame(tick);
    return () => {
      cancelled = true;
      if (rafRef.current != null) cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    };
  }, [reduceMotion, hasConnections, draw]);

  // Drop smoothing entries for lanes/connections that are no longer visible so
  // the cache stays bounded while nodes and selections come and go.
  useEffect(() => {
    const live = new Set<string>();
    if (layout) {
      for (const lane of layout.lanes) {
        if (!lane.dashed) live.add(lane.id);
      }
    }
    if (selectedConnId) live.add(miniRateKey(selectedConnId));
    for (const key of rateCacheRef.current.keys()) {
      if (!live.has(key)) rateCacheRef.current.delete(key);
    }
  }, [layout, selectedConnId]);

  // Drop selection when the selected node / connection disappears.
  useEffect(() => {
    if (selectedNodeKey && !views.byKey.has(selectedNodeKey)) {
      setSelectedNodeKey(null);
      setSelectedConnId(null);
    }
  }, [views, selectedNodeKey]);

  useEffect(() => {
    if (selectedConnId && !selectedRoute) setSelectedConnId(null);
  }, [selectedConnId, selectedRoute]);

  // Esc steps back one level: connection detail → node list → idle.
  useEffect(() => {
    if (!selectedNodeKey && !selectedConnId) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      // Let an open modal (e.g. the connection detail drawer) handle its own
      // Escape without clearing the dock selection behind it.
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
      if (selectedConnId) setSelectedConnId(null);
      else {
        setSelectedNodeKey(null);
        setSelectedConnId(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [selectedNodeKey, selectedConnId]);

  const selectNode = useCallback(
    (nodeKey: string) => {
      if (selectedNodeKey === nodeKey && !selectedConnId) {
        setSelectedNodeKey(null);
        return;
      }
      setSelectedNodeKey(nodeKey);
      setSelectedConnId(null);
      setDockCollapsed(false);
    },
    [selectedNodeKey, selectedConnId]
  );

  const clearSelection = useCallback(() => {
    setSelectedNodeKey(null);
    setSelectedConnId(null);
  }, []);

  const clearHover = useCallback((key: string) => {
    setHoverKey((prev) => (prev === key ? null : prev));
  }, []);

  const stagePoint = (event: MouseEvent<HTMLCanvasElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    const scrollEl = scrollRef.current;
    return {
      x: event.clientX - rect.left + (scrollEl?.scrollLeft ?? 0),
      y: event.clientY - rect.top + (scrollEl?.scrollTop ?? 0),
    };
  };

  const handleCanvasMove = (event: MouseEvent<HTMLCanvasElement>) => {
    const layoutNow = layoutRef.current;
    if (!layoutNow) return;
    const { x, y } = stagePoint(event);
    const lane = pickLane(layoutNow, x, y);
    if (!lane) {
      setLaneTip((prev) => (prev ? null : prev));
      return;
    }
    const scrollEl = scrollRef.current;
    const scrollLeft = scrollEl?.scrollLeft ?? 0;
    const scrollTop = scrollEl?.scrollTop ?? 0;
    const tipWidth = 236;
    const tipHeight = 92;
    // Flip against the visible scroll viewport, not the (tall) stage bounds.
    const viewRight = scrollLeft + (scrollEl?.clientWidth ?? layoutNow.width);
    const viewBottom = scrollTop + (scrollEl?.clientHeight ?? layoutNow.height);
    const left = x + 12 + tipWidth > viewRight ? x - tipWidth - 12 : x + 12;
    const top = y + 12 + tipHeight > viewBottom ? y - tipHeight - 12 : y + 12;
    setLaneTip({
      laneId: lane.id,
      x: Math.max(scrollLeft + 8, left),
      y: Math.max(scrollTop + 8, top),
    });
  };

  const handleCanvasLeave = () => setLaneTip(null);

  const handleCanvasClick = (event: MouseEvent<HTMLCanvasElement>) => {
    const layoutNow = layoutRef.current;
    if (!layoutNow) return;
    const { x, y } = stagePoint(event);
    const lane = pickLane(layoutNow, x, y);
    if (lane) selectNode(lane.nodeKey);
  };

  const handleScroll = () => {
    // A tooltip anchored to a stage point would drift away from its lane while
    // scrolling; drop it, then repaint at the new offset (needed for reduced
    // motion where the rAF loop is not running).
    setLaneTip((prev) => (prev ? null : prev));
    draw();
  };

  const tooltipLane = laneTip
    ? (layout?.lanes.find((lane) => lane.id === laneTip.laneId) ?? null)
    : null;
  const showProcessHint = findProcessMode !== "always";

  const renderNode = (view: FlowNodeView) => {
    if (!layout) return null;
    const rect = layout.boxes.get(view.key);
    if (!rect) return null;
    const dimmed = highlight != null && !highlight.nodes.has(view.key);
    return (
      <UnstyledButton
        key={view.key}
        type="button"
        aria-label={view.ariaLabel}
        aria-pressed={selectedNodeKey === view.key}
        title={t("connections.flow.openConnections")}
        style={{ left: rect.x, top: rect.y, width: rect.width, height: rect.height }}
        className={cn(NODE_CARD_CLASS, dimmed && "opacity-40", "cursor-pointer")}
        onMouseEnter={() => setHoverKey(view.key)}
        onMouseLeave={() => clearHover(view.key)}
        onFocus={() => setHoverKey(view.key)}
        onBlur={() => clearHover(view.key)}
        onClick={() => selectNode(view.key)}
      >
        <FlowCardBody view={view} />
      </UnstyledButton>
    );
  };

  const dockControls = (onClose?: () => void) => (
    <div className="flex shrink-0 items-center gap-1">
      <Button
        variant="ghost"
        size="icon-xs"
        title={t("connections.flow.collapseDock")}
        aria-label={t("connections.flow.collapseDock")}
        onClick={() => setDockCollapsed(true)}
      >
        <Icon icon={ChevronDown} />
      </Button>
      {onClose ? (
        <Button
          variant="ghost"
          size="icon-xs"
          title={t("connections.flow.closePanel")}
          aria-label={t("connections.flow.closePanel")}
          onClick={onClose}
        >
          <Icon icon={X} />
        </Button>
      ) : null}
    </div>
  );

  const renderDock = () => {
    if (dockCollapsed) {
      return (
        <div className="flex h-8 shrink-0 items-center justify-between gap-2 rounded-md border border-line bg-card px-3">
          <div className="flex min-w-0 items-center gap-2 text-caption text-fg-muted">
            {selectedNodeView ? (
              <>
                <span className="shrink-0">{flowColumnLabel(selectedNodeView.column, t)}</span>
                <FlowNodeTitle
                  column={selectedNodeView.column}
                  title={selectedNodeView.title}
                  className="truncate text-xs text-fg"
                />
                {selectedConn ? (
                  <Num className="truncate text-fg-secondary">{selectedConn.host}</Num>
                ) : null}
              </>
            ) : (
              <span className="truncate">{t("connections.flow.dockHint")}</span>
            )}
          </div>
          <Button
            variant="ghost"
            size="icon-xs"
            title={t("connections.flow.expandDock")}
            aria-label={t("connections.flow.expandDock")}
            onClick={() => setDockCollapsed(false)}
          >
            <Icon icon={ChevronUp} />
          </Button>
        </div>
      );
    }

    if (!selectedNodeView) {
      return (
        <DockShell label={t("connections.flow.dockAria")}>
          <div className="flex shrink-0 items-center justify-between gap-2 border-b border-line px-3 py-2">
            <div className="flex items-center gap-3 text-caption text-fg-muted">
              <span className="flex items-center gap-1.5">
                <span className="h-1.5 w-1.5 rounded-full bg-accent" aria-hidden="true" />
                {t("connections.flow.hub.download")}
              </span>
              <span className="flex items-center gap-1.5">
                <span className="h-1.5 w-1.5 rounded-full bg-fg-muted" aria-hidden="true" />
                {t("connections.flow.hub.upload")}
              </span>
            </div>
            {dockControls()}
          </div>
          <div className="flex min-h-0 flex-1 items-center justify-center px-3 text-center text-caption text-fg-muted">
            {t("connections.flow.dockHint")}
          </div>
        </DockShell>
      );
    }

    if (selectedConn) {
      return (
        <DockShell label={t("connections.flow.dockAria")}>
          <div className="flex shrink-0 items-center gap-2 border-b border-line px-3 py-2">
            <TextButton className="text-xs" onClick={() => setSelectedConnId(null)}>
              ← {t("connections.flow.backToNode", { name: selectedNodeView.title })}
            </TextButton>
            <div className="min-w-0 flex-1" />
            {dockControls(clearSelection)}
          </div>
          <div className="flex min-h-0 flex-1 gap-4 px-3 py-2">
            <div className="flex min-w-0 flex-1 flex-col">
              <div className="flex min-w-0 items-baseline gap-2">
                <Num className="truncate text-xs font-medium text-fg">{selectedConn.host}</Num>
                <Num className="shrink-0 text-caption text-fg-muted">
                  {selectedConn.network.toUpperCase()} / {selectedConn.type}
                </Num>
              </div>
              <div className="mt-0.5 truncate text-caption text-fg-muted">
                {t("connections.detail.fields.source")} {selectedConn.sourceIP} ·{" "}
                {t("connections.detail.fields.destinationIp")} {selectedConn.destinationIP}
              </div>
              <div className="mt-1.5 flex flex-wrap items-baseline gap-x-3 gap-y-0.5">
                <Num className="text-caption text-fg-secondary">
                  <span className="text-accent">↓</span> {formatSpeed(selectedConn.downloadSpeed)}
                </Num>
                <Num className="text-caption text-fg-muted">
                  ↑ {formatSpeed(selectedConn.uploadSpeed)}
                </Num>
                <Num className="text-caption text-fg-muted">
                  {formatBytes(selectedConn.download)} / {formatBytes(selectedConn.upload)}
                </Num>
                <span className="text-caption text-fg-muted">
                  {t("connections.flow.established", {
                    ago: formatRelativeTime(selectedConn.startTime),
                  })}
                </span>
              </div>
              <div className="mt-auto flex flex-wrap items-center gap-2 pt-1">
                <Button
                  variant="secondary"
                  size="xs"
                  onClick={() => onOpenConnectionDetail(selectedConn)}
                >
                  {t("connections.flow.fullDetail")}
                </Button>
                <Button
                  variant="ghost"
                  size="xs"
                  className="text-danger hover:bg-danger-soft"
                  onClick={() => onCloseConnection(selectedConn)}
                >
                  {t("connections.disconnectTitle")}
                </Button>
              </div>
            </div>
            <div className="flex min-h-0 min-w-0 flex-1 items-start overflow-y-auto border-l border-line pl-4">
              <canvas ref={miniCanvasRef} aria-hidden="true" className="block shrink-0" />
              <div className="min-w-0 flex-1">
                {stations.map((station, index) => (
                  <div key={index} className="flex h-8 min-w-0 flex-col justify-center pl-2">
                    <Num className="truncate text-xs text-fg">{station.label}</Num>
                    <span className="truncate text-caption text-fg-muted">{station.sub}</span>
                  </div>
                ))}
              </div>
            </div>
          </div>
        </DockShell>
      );
    }

    return (
      <DockShell label={t("connections.flow.dockAria")}>
        <div className="flex shrink-0 items-center gap-2 border-b border-line px-3 py-2">
          <div className="flex min-w-0 flex-1 items-baseline gap-2">
            <span className="shrink-0 text-caption text-fg-muted">
              {flowColumnLabel(selectedNodeView.column, t)}
            </span>
            <FlowNodeTitle
              column={selectedNodeView.column}
              title={selectedNodeView.title}
              className="truncate text-xs font-medium text-fg"
            />
            <span className="shrink-0 text-caption text-fg-muted">
              {t("connections.flow.connectionCount", { count: selectedNodeRows.length })}
            </span>
            <span className="flex shrink-0 items-baseline gap-2">
              <Num className="text-caption text-fg-secondary">
                <span className="text-accent">↓</span> {formatSpeed(selectedNodeView.down)}
              </Num>
              <Num className="text-caption text-fg-muted">↑ {formatSpeed(selectedNodeView.up)}</Num>
            </span>
          </div>
          {dockControls(clearSelection)}
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto">
          {selectedNodeRows.map((conn) => (
            <UnstyledButton
              key={conn.id}
              type="button"
              className="flex w-full items-center gap-3 border-b border-line px-3 py-2 text-left transition-colors last:border-b-0 hover:bg-elevated"
              onClick={() => setSelectedConnId(conn.id)}
            >
              <Num className="min-w-0 flex-1 truncate text-xs text-fg">{conn.host}</Num>
              <Num className="hidden min-w-0 flex-[1.2] truncate text-caption text-fg-secondary sm:block">
                {connectionRuleLabel(conn)}
              </Num>
              <span className="hidden min-w-0 flex-1 truncate text-caption text-fg-muted lg:block">
                {conn.chains.join(" ← ")}
              </span>
              <span className="flex shrink-0 items-baseline gap-2.5">
                <Num className="text-caption text-fg-secondary">
                  <span className="text-accent">↓</span> {formatSpeed(conn.downloadSpeed)}
                </Num>
                <Num className="text-caption text-fg-muted">↑ {formatSpeed(conn.uploadSpeed)}</Num>
              </span>
            </UnstyledButton>
          ))}
        </div>
      </DockShell>
    );
  };

  const columnLabelClass = "pointer-events-none absolute text-caption text-fg-muted";
  const columnLabels: Array<{ key: keyof FlowLayout["labels"]; text: string }> = [
    { key: "ingress", text: t("connections.flow.columns.ingress") },
    { key: "hub", text: t("connections.flow.columns.core") },
    { key: "rules", text: t("connections.flow.columns.rules") },
    { key: "egress", text: t("connections.flow.columns.egress") },
  ];

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2.5">
      {showProcessHint ? (
        <InlineAlert
          variant="info"
          className="shrink-0"
          action={
            <TextButton tone="accent" className="shrink-0 text-xs" onClick={onOpenSettings}>
              {t("connections.flow.openSettings")}
            </TextButton>
          }
        >
          {t("connections.flow.processHint")}
        </InlineAlert>
      ) : null}

      <div
        ref={scrollRef}
        onScroll={handleScroll}
        className="min-h-0 flex-1 overflow-auto border-t border-line"
      >
        <div
          ref={stageRef}
          className="relative h-full w-full"
          style={{ minWidth: FLOW_MIN_WIDTH, minHeight: stageMinHeight }}
        >
          {!hasConnections ? (
            <EmptyState icon={Activity} className="h-full">
              {t("connections.flow.noActive")}
            </EmptyState>
          ) : (
            <>
              {/* Sticky viewport-sized canvas: tall expanded columns scroll
                  over a small backing store that redraws with the offset. */}
              <div className="pointer-events-none sticky top-0 left-0 h-0 w-0">
                <canvas
                  ref={canvasRef}
                  aria-hidden="true"
                  className={cn(
                    "pointer-events-auto absolute top-0 left-0 block",
                    laneTip ? "cursor-pointer" : "cursor-default"
                  )}
                  onMouseMove={handleCanvasMove}
                  onMouseLeave={handleCanvasLeave}
                  onClick={handleCanvasClick}
                />
              </div>
              {layout ? (
                <>
                  {columnLabels.map((label) => (
                    <span
                      key={label.key}
                      className={columnLabelClass}
                      style={{
                        left: layout.labels[label.key].x,
                        top: layout.labels[label.key].y,
                      }}
                    >
                      {label.text}
                    </span>
                  ))}
                  <div
                    className="pointer-events-none absolute flex flex-col items-center justify-center gap-0.5 rounded-2xl border border-line-strong bg-elevated text-center"
                    style={{
                      left: layout.hub.x,
                      top: layout.hub.y,
                      width: layout.hub.width,
                      height: layout.hub.height,
                    }}
                  >
                    <span className="text-caption text-fg-muted">
                      {t("connections.flow.hub.kicker")}
                    </span>
                    <span className="text-title font-semibold text-fg">
                      {t("connections.flow.hub.title")}
                    </span>
                    <span className="text-caption text-fg-muted">
                      {t("connections.flow.hub.sub")}
                    </span>
                    <span className="mt-3 flex flex-col items-center gap-1.5">
                      <span className="flex flex-col items-center">
                        <span className="text-caption text-fg-muted">
                          {t("connections.flow.hub.download")}
                        </span>
                        <Num className="text-body font-semibold text-fg">
                          {formatSpeed(model.totalDown)}
                        </Num>
                      </span>
                      <span className="flex flex-col items-center">
                        <span className="text-caption text-fg-muted">
                          {t("connections.flow.hub.upload")}
                        </span>
                        <Num className="text-body font-semibold text-fg">
                          {formatSpeed(model.totalUp)}
                        </Num>
                      </span>
                    </span>
                  </div>

                  {views.ingress.map(renderNode)}
                  {views.rules.map(renderNode)}
                  {views.egress.map(renderNode)}

                  {tooltipLane && laneTip ? (
                    <div
                      className="pointer-events-none absolute z-20 max-w-[260px] rounded-lg border border-line-strong bg-elevated px-2.5 py-2 shadow-md"
                      style={{ left: laneTip.x, top: laneTip.y }}
                    >
                      <div className="text-caption text-fg-muted">{tooltipLane.kicker}</div>
                      <Num as="div" className="mt-0.5 text-xs text-fg">
                        {tooltipLane.title}
                      </Num>
                      <div className="mt-1.5 flex gap-3 text-caption text-fg-secondary">
                        <Num>
                          <span className="text-accent">↓</span> {formatSpeed(tooltipLane.down)}
                        </Num>
                        <Num>
                          <span className="text-fg-muted">↑</span> {formatSpeed(tooltipLane.up)}
                        </Num>
                      </div>
                    </div>
                  ) : null}
                </>
              ) : null}
            </>
          )}
        </div>
      </div>

      {renderDock()}
    </div>
  );
}
