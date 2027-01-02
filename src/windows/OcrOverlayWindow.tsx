import { t } from '../lib/i18n';
import { useCallback, useEffect, useRef, useState } from 'react';
import { CrosshairOcrIcon } from '../components/ui/Icons';
import TactileCopyButton from '../components/ui/TactileCopyButton';
import {
  bindOverlayEvents,
  cancelOcrCapture,
  copyText,
  extractErrorMessage,
  getMockOcrSnapshotDataUrl,
  isTauri,
  listenEvent,
  submitOcrSelection,
} from '../lib/tauri';
import { ocrSelection, type DragBox } from '../lib/ocrGeometry';
import type { OcrRegionRequest, OcrResult } from '../types';
import { formatLangShort, formatSecondsRu } from '../types';

const viewport = () => ({ width: window.innerWidth, height: window.innerHeight });

export default function OcrOverlayWindow() {
  const inTauri = isTauri();
  const [imageUrl, setImageUrl] = useState<string>(() =>
    inTauri ? '' : getMockOcrSnapshotDataUrl()
  );
  const [snapshot, setSnapshot] = useState({ width: 0, height: 0 });
  const [drag, setDrag] = useState<DragBox | null>(null);
  const [busy, setBusy] = useState<boolean>(false);
  const [previewResult, setPreviewResult] = useState<OcrResult | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const draggingRef = useRef<boolean>(false);
  const captureId = useRef(0);

  useEffect(() => {
    let active = true;
    const reset = () => {
      captureId.current++;
      draggingRef.current = false;
      setDrag(null);
      setPreviewResult(null);
      setErrorMsg(null);
      setBusy(false);
    };
    const unbind = bindOverlayEvents(
      listenEvent('ocr:snapshot', (ev) => {
        if (!active) return;
        reset();
        setImageUrl(ev.image_data_url);
        setSnapshot({ width: ev.width, height: ev.height });
      }),
      listenEvent('ocr:cleared', () => {
        if (!active) return;
        reset();
        setImageUrl('');
        setSnapshot({ width: 0, height: 0 });
      }),
    );

    return () => {
      active = false;
      unbind();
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

  const submitBox = useCallback(
    async (region: OcrRegionRequest) => {
      if (!imageUrl || !region.width || !region.height) return;
      const id = captureId.current;
      draggingRef.current = false;
      setBusy(true);
      try {
        const res = await submitOcrSelection(region);
        if (captureId.current !== id) return;
        setBusy(false);
        setDrag(null);
        if (!inTauri) {
          setPreviewResult(res);
        }
      } catch (err) {
        if (captureId.current !== id) return;
        setBusy(false);
        setDrag(null);
        setErrorMsg(extractErrorMessage(err, t('Не удалось распознать текст')));
      }
    },
    [inTauri, imageUrl]
  );

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        void handleCancel();
      } else if (e.key === 'Enter' && !busy) {
        e.preventDefault();
        void submitBox({ x: 0, y: 0, ...snapshot, scale_factor: 1 });
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [handleCancel, submitBox, busy, snapshot]);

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

    const selection = ocrSelection(snapshot, viewport(), { ...drag, curX: e.clientX, curY: e.clientY });
    if (!selection || selection.region.width < 6 || selection.region.height < 6) {
      setDrag(null);
      return;
    }

    await submitBox(selection.region);
  };

  const rect = drag ? ocrSelection(snapshot, viewport(), drag) : null;

  return (
    <div
      className="ocr-overlay"
      role="application"
      aria-label={t('Выделение области экрана для OCR-перевода')}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={(e) => void onPointerUp(e)}
      onPointerCancel={() => {
        draggingRef.current = false;
        setDrag(null);
      }}
      onContextMenu={(e) => e.preventDefault()}
    >
      {imageUrl && (
        <img
          src={imageUrl}
          alt=""
          className="ocr-snapshot-img"
          draggable={false}
          onLoad={({ currentTarget }) => {
            if (!inTauri) setSnapshot({ width: currentTarget.naturalWidth, height: currentTarget.naturalHeight });
          }}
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
            {`${rect.region.width} × ${rect.region.height} px`}
          </span>
        </div>
      )}

      <div className="ocr-instruction-pill" role="status">
        <span className="badge ok">
          <CrosshairOcrIcon size={13} />
          <span>OCR</span>
        </span>
        {busy ? (
          <span>{t('Распознаю текст и открываю перевод…')}</span>
        ) : errorMsg ? (
          <span>{errorMsg}</span>
        ) : (
          <>
            <span>{t('Выделите область с текстом')}</span>
            <span className="kbd">Enter</span>
            <span>{t('весь экран')}</span>
            <span className="kbd">Esc</span>
            <span>{t('отмена')}</span>
          </>
        )}
      </div>

      {previewResult && (
        <div
          className="ocr-preview-result"
          role="region"
          aria-label={t('Результат OCR-перевода')}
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
              label={t('Копировать перевод')}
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
