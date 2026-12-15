/**
 * 右侧灵动岛的几何运算。
 *
 * 与 TMML 的底部 Dock 不同，这里岛是竖排在视口右侧的一条列：
 * - 胶囊纵向排布，靠右对齐；
 * - 展开面板从被点胶囊的矩形向右「长出来」，最终占据右侧一大块；
 * - 面板宽度按视口宽高选取，保证内容区不挤。
 *
 * 全部是纯函数，方便单测与不依赖 DOM。
 */

/** 视口坐标下的矩形。 */
export interface IslandRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** 矩形加圆角。 */
export interface IslandGeom extends IslandRect {
  radius: number;
}

/** 岛与视口边缘的间距。 */
export const ISLAND_MARGIN = 14;
/** 胶囊列的宽度。 */
export const DOCK_WIDTH = 64;
/** 面板圆角。 */
export const PANEL_RADIUS = 24;

/** 缓动曲线：进入略弹，收起更利落。 */
export const EASE_EMPHASIZED = "cubic-bezier(.32,.72,.24,1)";
export const EASE_STANDARD = "cubic-bezier(.4,0,.2,1)";

/**
 * 展开面板的终态几何。
 *
 * 面板占据右侧一大块、垂直居中：宽度取视口 52%（限制在 380–720），高度留出上下边距。
 * 面板右缘给胶囊列留出空间，展开时胶囊仍然可见可点。
 */
export function panelGeomFor(viewWidth: number, viewHeight: number): IslandGeom {
  const margin = ISLAND_MARGIN;
  // 胶囊列宽度 + 两侧留白：面板不能盖住它
  const dockSpace = DOCK_WIDTH + margin * 2;
  const width = Math.min(720, Math.max(380, viewWidth * 0.52));
  const height = Math.min(620, Math.max(320, viewHeight - 96));

  return {
    left: Math.max(margin, viewWidth - dockSpace - width),
    top: Math.max(margin, (viewHeight - height) / 2),
    width,
    height,
    radius: PANEL_RADIUS,
  };
}

/** 读取元素在视口坐标下的矩形。 */
export function rectOfEl(el: Element | null | undefined): IslandRect | null {
  if (!el) return null;
  const r = el.getBoundingClientRect();
  return { left: r.left, top: r.top, width: r.width, height: r.height };
}

/**
 * 读取元素「忽略 transform」后的布局矩形。
 * transition-group 的 FLIP 会把位移写成行内 transform，此时 getBoundingClientRect
 * 返回的是动画中间态；落点胶囊需要的是最终布局矩形。
 */
export function layoutRectOf(el: Element | null | undefined): IslandRect | null {
  const rect = rectOfEl(el);
  if (!rect) return null;
  const raw = getComputedStyle(el!).transform;
  if (!raw || raw === "none") return rect;
  let m: DOMMatrixReadOnly;
  try {
    m = new DOMMatrixReadOnly(raw);
  } catch {
    return rect;
  }
  const sx = Math.abs(m.a) > 1e-6 ? m.a : 1;
  const sy = Math.abs(m.d) > 1e-6 ? m.d : 1;
  const width = rect.width / sx;
  const height = rect.height / sy;
  return {
    left: rect.left + rect.width / 2 - m.m41 - width / 2,
    top: rect.top + rect.height / 2 - m.m42 - height / 2,
    width,
    height,
  };
}

/** 读取元素几何（矩形 + 圆角）。 */
export function geomOfEl(el: Element | null | undefined, fallbackRadius = 0): IslandGeom | null {
  const rect = rectOfEl(el);
  if (!rect) return null;
  let radius = fallbackRadius;
  if (el) {
    const value = parseFloat(getComputedStyle(el).borderTopLeftRadius);
    if (Number.isFinite(value)) radius = value;
  }
  return { ...rect, radius };
}

/** 把几何写进行内样式。 */
export function applyGeom(el: HTMLElement | null | undefined, g: IslandGeom): void {
  if (!el) return;
  el.style.left = `${g.left}px`;
  el.style.top = `${g.top}px`;
  el.style.width = `${g.width}px`;
  el.style.height = `${g.height}px`;
  el.style.borderRadius = `${g.radius}px`;
}

/** 构建几何形变关键帧。 */
export function geomKeyframes(
  from: IslandGeom,
  to: IslandGeom,
  extra: { from?: Keyframe; to?: Keyframe } = {},
): Keyframe[] {
  return [
    {
      left: `${from.left}px`,
      top: `${from.top}px`,
      width: `${from.width}px`,
      height: `${from.height}px`,
      borderRadius: `${from.radius}px`,
      ...extra.from,
    },
    {
      left: `${to.left}px`,
      top: `${to.top}px`,
      width: `${to.width}px`,
      height: `${to.height}px`,
      borderRadius: `${to.radius}px`,
      ...extra.to,
    },
  ];
}

/** 等待若干动画帧。 */
export function waitFrames(n = 2): Promise<void> {
  return new Promise((resolve) => {
    let left = n;
    const step = () => {
      if (left <= 0) resolve();
      else {
        left -= 1;
        requestAnimationFrame(step);
      }
    };
    requestAnimationFrame(step);
  });
}

/** 用户是否偏好减少动效。 */
export function prefersReducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true
  );
}

/** 收敛元素的动画残留。 */
export function resetAnim(el: HTMLElement | null | undefined): void {
  if (!el) return;
  el.style.transform = "";
  el.style.opacity = "";
  el.style.transition = "";
}
