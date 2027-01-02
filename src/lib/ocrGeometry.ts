import type { OcrRegionRequest } from '../types';

interface Size {
  width: number;
  height: number;
}

export interface DragBox {
  startX: number;
  startY: number;
  curX: number;
  curY: number;
}

// Match the centered object-fit: contain image, including fractional CSS offsets.
export function ocrSelection(snapshot: Size, viewport: Size, drag: DragBox) {
  if (snapshot.width <= 0 || snapshot.height <= 0 || viewport.width <= 0 || viewport.height <= 0) {
    return null;
  }
  const scale = Math.min(viewport.width / snapshot.width, viewport.height / snapshot.height);
  const offsetX = (viewport.width - snapshot.width * scale) / 2;
  const offsetY = (viewport.height - snapshot.height * scale) / 2;
  const left = Math.max(offsetX, Math.min(drag.startX, drag.curX));
  const top = Math.max(offsetY, Math.min(drag.startY, drag.curY));
  const right = Math.min(viewport.width - offsetX, Math.max(drag.startX, drag.curX));
  const bottom = Math.min(viewport.height - offsetY, Math.max(drag.startY, drag.curY));
  if (right <= left || bottom <= top) return null;

  // Round the endpoints separately. Rust multiplies these coordinates by scale_factor.
  const x = Math.round((left - offsetX) / scale);
  const y = Math.round((top - offsetY) / scale);
  const region: OcrRegionRequest = {
    x,
    y,
    width: Math.round((right - offsetX) / scale) - x,
    height: Math.round((bottom - offsetY) / scale) - y,
    scale_factor: 1,
  };
  return { left, top, width: right - left, height: bottom - top, region };
}
