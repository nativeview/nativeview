import {
  decodeDrawList,
  type NvDrawListError,
  type NvDrawListSink,
} from '../ts/nv_draw_list.generated.ts';

function rgbaCss(packed: number): string {
  const r = packed & 0xff;
  const g = (packed >>> 8) & 0xff;
  const b = (packed >>> 16) & 0xff;
  const a = (packed >>> 24) & 0xff;
  if (a === 255) return `rgb(${r},${g},${b})`;
  return `rgba(${r},${g},${b},${(a / 255).toFixed(4)})`;
}

/**
 * Validates and paints a flat `nv.res.draw_list` byte stream directly onto a HTML5 Canvas2D
 * context within `(0, 0, width, height)` in logical pixels. Returns `null` on success or an
 * `NvDrawListError` string on malformed input.
 */
export function paintDrawList2D(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  bytes: Uint8Array,
): NvDrawListError | null {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    return null;
  }

  let polyActive = false;
  let polySingleDot = false;
  let polyDotRadius = 0.5;
  let polyColor = 0;

  ctx.save();
  try {
    ctx.beginPath();
    ctx.rect(0, 0, width, height);
    ctx.clip();

    const sink: NvDrawListSink = {
      onClear(color: number): void {
        const a = (color >>> 24) & 0xff;
        if (a === 0) {
          ctx.clearRect(0, 0, width, height);
          return;
        }
        ctx.save();
        ctx.globalCompositeOperation = 'copy';
        ctx.fillStyle = rgbaCss(color);
        ctx.fillRect(0, 0, width, height);
        ctx.restore();
      },
      onFillRect(x: number, y: number, w: number, h: number, color: number): void {
        if (w <= 0 || h <= 0 || ((color >>> 24) & 0xff) === 0) return;
        ctx.fillStyle = rgbaCss(color);
        ctx.fillRect(x, y, w, h);
      },
      onFillRoundedRect(
        x: number,
        y: number,
        w: number,
        h: number,
        radius: number,
        color: number,
      ): void {
        if (w <= 0 || h <= 0 || ((color >>> 24) & 0xff) === 0) return;
        const r = Math.max(0, Math.min(radius, Math.min(w, h) * 0.5));
        ctx.fillStyle = rgbaCss(color);
        ctx.beginPath();
        if (r <= 0) {
          ctx.rect(x, y, w, h);
        } else if (typeof ctx.roundRect === 'function') {
          ctx.roundRect(x, y, w, h, r);
        } else {
          ctx.moveTo(x + r, y);
          ctx.arcTo(x + w, y, x + w, y + h, r);
          ctx.arcTo(x + w, y + h, x, y + h, r);
          ctx.arcTo(x, y + h, x, y, r);
          ctx.arcTo(x, y, x + w, y, r);
          ctx.closePath();
        }
        ctx.fill();
      },
      onFillCircle(cx: number, cy: number, radius: number, color: number): void {
        if (radius <= 0 || ((color >>> 24) & 0xff) === 0) return;
        ctx.fillStyle = rgbaCss(color);
        ctx.beginPath();
        ctx.arc(cx, cy, radius, 0, Math.PI * 2);
        ctx.fill();
      },
      onStrokeLine(
        x0: number,
        y0: number,
        x1: number,
        y1: number,
        lineWidth: number,
        color: number,
      ): void {
        if (lineWidth <= 0 || ((color >>> 24) & 0xff) === 0) return;
        ctx.strokeStyle = rgbaCss(color);
        ctx.lineWidth = lineWidth;
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';
        ctx.beginPath();
        ctx.moveTo(x0, y0);
        ctx.lineTo(x1, y1);
        ctx.stroke();
      },
      onStrokePolylineStart(count: number, lineWidth: number, color: number): void {
        const visible = lineWidth > 0 && ((color >>> 24) & 0xff) !== 0;
        polySingleDot = count === 1 && visible;
        polyActive = count >= 2 && visible;
        polyColor = color;
        if (polySingleDot) {
          polyDotRadius = Math.max(lineWidth * 0.5, 0.5);
          return;
        }
        if (!polyActive) return;
        ctx.strokeStyle = rgbaCss(color);
        ctx.lineWidth = lineWidth;
        ctx.lineCap = 'round';
        ctx.lineJoin = 'round';
        ctx.beginPath();
      },
      onStrokePolylinePoint(index: number, x: number, y: number): void {
        if (polySingleDot) {
          if (index === 0) {
            ctx.fillStyle = rgbaCss(polyColor);
            ctx.beginPath();
            ctx.arc(x, y, polyDotRadius, 0, Math.PI * 2);
            ctx.fill();
          }
          return;
        }
        if (!polyActive) return;
        if (index === 0) {
          ctx.moveTo(x, y);
        } else {
          ctx.lineTo(x, y);
        }
      },
      onStrokePolylineEnd(): void {
        if (polyActive) {
          ctx.stroke();
        }
        polyActive = false;
        polySingleDot = false;
      },
      onClipRect(x: number, y: number, w: number, h: number): void {
        ctx.save();
        ctx.beginPath();
        ctx.rect(x, y, Math.max(0, w), Math.max(0, h));
        ctx.clip();
      },
      onRestoreClip(): void {
        ctx.restore();
      },
    };

    return decodeDrawList(bytes, sink);
  } finally {
    ctx.restore();
  }
}
