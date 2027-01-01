import { useCallback, useEffect, useRef, useState } from 'react';
import { CrosshairOcrIcon } from '../components/ui/Icons';
import TactileCopyButton from '../components/ui/TactileCopyButton';
import {
  cancelOcrCapture,
  copyText,
  extractErrorMessage,
  getMockOcrSnapshotDataUrl,
  isTauri,
  listenEvent,
  submitOcrSelection,
} from '../lib/tauri';
import type { OcrResult } from '../types';
import { formatLangShort, formatSecondsRu } from '../types';

interface DragBox {
  startX: number;
  startY: number;
  curX: number;
  curY: number;
}

export default function OcrOverlayWindow() {
  const inTauri = isTauri();
  const [imageUrl, setImageUrl] = useState<string>(() =>
    inTauri ? '' : getMockOcrSnapshotDataUrl()
  );
  const [scaleFactor, setScaleFactor] = useState<number>(() =>
    typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1
  );
  const [snapWidth, setSnapWidth] = useState<number>(0);
  const [drag, setDrag] = useState<DragBox | null>(null);
  const [busy, setBusy] = useState<boolean>(false);
  const [previewResult, setPreviewResult] = useState<OcrResult | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const draggingRef = useRef<boolean>(false);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    listenEvent('ocr:snapshot', (ev) => {
      if (!active) return;
      setImageUrl(ev.image_data_url);
      if (ev.width > 0) {
        setSnapWidth(ev.width);
      }
      if (ev.scale_factor > 0) {
        setScaleFactor(ev.scale_factor);
      }
      setDrag(null);
      setPreviewResult(null);
      setErrorMsg(null);
      setBusy(false);
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {});

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const handleCancel = useCallback(async () => {
    draggingRef.current = false;
    setDrag(null);
    try {
      await cancelOcrCapture();
    } catch {
      // Ignore
    }
  }, []);

  const computeEffectiveScale = useCallback(() => {
    if (snapWidth > 0 && typeof window !== 'undefined' && window.innerWidth > 0) {
      return snapWidth / window.innerWidth;
    }
    return scaleFactor || (typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1);
  }, [snapWidth, scaleFactor]);

  const submitBox = useCallback(
    async (x: number, y: number, width: number, height: number) => {
      setBusy(true);
      try {
        const res = await submitOcrSelection({
          x,
          y,
          width,
          height,
          scale_factor: computeEffectiveScale(),
        });
        setBusy(false);
        setDrag(null);
        if (!inTauri) {
          setPreviewResult(res);
        }
      } catch (err) {
        setBusy(false);
        setDrag(null);
        setErrorMsg(extractErrorMessage(err, 'Не удалось распознать текст'));
      }
    },
    [computeEffectiveScale, inTauri]
  );

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        void handleCancel();
      } else if (e.key === 'Enter' && !busy) {
        e.preventDefault();
        void submitBox(0, 0, window.innerWidth, window.innerHeight);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [handleCancel, submitBox, busy]);

  const onPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button === 2) {
      e.preventDefault();
      void handleCancel();
      return;
    }
    if (e.button !== 0 || busy) return;
    setErrorMsg(null);
    setPreviewResult(null);
    draggingRef.current = true;
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // Synthetic pointer events may not register an active pointer id
    }
    setDrag({
      startX: e.clientX,
      startY: e.clientY,
      curX: e.clientX,
      curY: e.clientY,
    });
  };

  const onPointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current) return;
    setDrag((prev) =>
      prev
        ? {
            ...prev,
            curX: e.clientX,
            curY: e.clientY,
          }
        : null
    );
  };

  const onPointerUp = async (e: React.PointerEvent<HTMLDivElement>) => {
    if (!draggingRef.current || !drag) return;
    draggingRef.current = false;
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // Ignore
    }

    const x = Math.round(Math.min(drag.startX, e.clientX));
    const y = Math.round(Math.min(drag.startY, e.clientY));
    const width = Math.round(Math.abs(e.clientX - drag.startX));
    const height = Math.round(Math.abs(e.clientY - drag.startY));

    if (width < 8 || height < 8) {
      setDrag(null);
      return;
    }

    await submitBox(x, y, width, height);
  };

  const rect = drag
    ? {
        left: Math.min(drag.startX, drag.curX),
        top: Math.min(drag.startY, drag.curY),
        width: Math.abs(drag.curX - drag.startX),
        height: Math.abs(drag.curY - drag.startY),
      }
    : null;

  return (
    <div
      className="ocr-overlay"
      role="application"
      aria-label="Выделение области экрана для OCR-перевода"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={(e) => void onPointerUp(e)}
      onContextMenu={(e) => {
        e.preventDefault();
        void handleCancel();
      }}
    >
      {imageUrl && (
        <img
          src={imageUrl}
          alt=""
          className="ocr-snapshot-img"
          draggable={false}
        />
      )}

      {!rect && <div className="ocr-dim-full" aria-hidden="true" />}

      {rect && (
        <div
          className="ocr-selection-box"
          style={{
            left: `${rect.left}px`,
            top: `${rect.top}px`,
            width: `${rect.width}px`,
            height: `${rect.height}px`,
          }}
        >
          {busy && <div className="ocr-scan-beam" aria-hidden="true" />}
          <span className={`ocr-size-badge tabular${rect.top < 38 ? ' inside' : ''}`}>
            {`${Math.round(rect.width)} × ${Math.round(rect.height)} px`}
          </span>
        </div>
      )}

      <div className="ocr-instruction-pill" role="status">
        <span className="badge ok">
          <CrosshairOcrIcon size={13} />
          <span>OCR</span>
        </span>
        {busy ? (
          <span>Распознаю текст и открываю перевод…</span>
        ) : errorMsg ? (
          <span>{errorMsg}</span>
        ) : (
          <>
            <span>Выделите область с текстом</span>
            <span className="kbd">Enter</span>
            <span>весь экран</span>
            <span className="kbd">Esc</span>
            <span>отмена</span>
          </>
        )}
      </div>

      {previewResult && (
        <div
          className="ocr-preview-result"
          role="region"
          aria-label="Результат OCR-перевода"
          onPointerDown={(e) => e.stopPropagation()}
        >
          <div className="pane-label">
            <span>
              {`OCR (${formatLangShort(previewResult.detected_lang)} → ${formatLangShort(
                previewResult.tgt_lang
              )}) • ${formatSecondsRu(previewResult.elapsed_ms)}`}
            </span>
            <TactileCopyButton
              variant="primary"
              size="xs"
              label="Копировать перевод"
              onCopy={async () => {
                const txt = previewResult.translated_text || previewResult.recognized_text;
                if (!txt) return false;
                await copyText(txt);
                return true;
              }}
            />
          </div>
          <div style={{ fontSize: 12, color: 'var(--text-muted)' }}>
            {previewResult.recognized_text}
          </div>
          <div style={{ fontSize: 13.5, fontWeight: 600 }}>
            {previewResult.translated_text || previewResult.recognized_text}
          </div>
        </div>
      )}
    </div>
  );
}
