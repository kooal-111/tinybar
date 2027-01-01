import type { ReactNode } from 'react';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';

export interface SegmentOption<T extends string | number> {
  value: T;
  label: string;
  title?: string;
  icon?: ReactNode;
  badge?: string;
  disabled?: boolean;
}

export interface SegmentedControlProps<T extends string | number> {
  options: readonly SegmentOption<T>[];
  value: T;
  onChange: (next: T) => void;
  ariaLabel: string;
  size?: 'sm' | 'md';
  className?: string;
}

/**
 * Tactile Obsidian Glass segmented control with a hardware-accelerated spring-sliding thumb.
 * Measures button geometry in `ResizeObserver` / `useLayoutEffect` (never during render)
 * and supports full WAI-ARIA `radiogroup` keyboard navigation.
 */
export default function SegmentedControl<T extends string | number>({
  options,
  value,
  onChange,
  ariaLabel,
  size = 'md',
  className,
}: SegmentedControlProps<T>) {
  const trackRef = useRef<HTMLDivElement | null>(null);
  const btnRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const [thumb, setThumb] = useState<{ x: number; w: number; ready: boolean }>({
    x: 0,
    w: 0,
    ready: false,
  });

  const activeIndex = Math.max(
    0,
    options.findIndex((o) => o.value === value)
  );

  const measure = useCallback(() => {
    const track = trackRef.current;
    const activeBtn = btnRefs.current[activeIndex];
    if (!track || !activeBtn) return;
    const x = activeBtn.offsetLeft;
    const w = activeBtn.offsetWidth;
    setThumb((prev) =>
      prev.x === x && prev.w === w && prev.ready ? prev : { x, w, ready: w > 0 }
    );
  }, [activeIndex]);

  useLayoutEffect(() => {
    measure();
  }, [measure, options.length]);

  useEffect(() => {
    const track = trackRef.current;
    if (!track || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => measure());
    ro.observe(track);
    for (const btn of btnRefs.current) {
      if (btn) ro.observe(btn);
    }
    return () => ro.disconnect();
  }, [measure, options.length]);

  const moveSelection = (dir: -1 | 1) => {
    const enabledIndices = options
      .map((o, idx) => (o.disabled ? -1 : idx))
      .filter((idx) => idx >= 0);
    if (enabledIndices.length === 0) return;
    const pos = enabledIndices.indexOf(activeIndex);
    const nextIdx =
      enabledIndices[(pos + dir + enabledIndices.length) % enabledIndices.length];
    onChange(options[nextIdx].value);
    btnRefs.current[nextIdx]?.focus();
  };

  return (
    <div
      ref={trackRef}
      role="radiogroup"
      aria-label={ariaLabel}
      className={`seg-group seg-${size}${className ? ` ${className}` : ''}`}
    >
      {thumb.ready && (
        <span
          className="seg-thumb"
          aria-hidden="true"
          style={{
            width: `${thumb.w}px`,
            transform: `translate3d(${thumb.x}px, 0, 0)`,
          }}
        />
      )}
      {options.map((opt, idx) => {
        const isActive = opt.value === value;
        return (
          <button
            key={String(opt.value)}
            ref={(el) => {
              btnRefs.current[idx] = el;
            }}
            type="button"
            role="radio"
            aria-checked={isActive}
            disabled={opt.disabled}
            tabIndex={isActive ? 0 : -1}
            title={opt.title}
            className={`seg-btn${isActive ? ' active' : ''}`}
            onClick={() => {
              if (!opt.disabled) onChange(opt.value);
            }}
            onKeyDown={(e) => {
              if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
                e.preventDefault();
                moveSelection(1);
              } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
                e.preventDefault();
                moveSelection(-1);
              }
            }}
          >
            {opt.icon && <span className="seg-btn-icon">{opt.icon}</span>}
            <span>{opt.label}</span>
            {opt.badge && <span className="seg-btn-badge">{opt.badge}</span>}
          </button>
        );
      })}
    </div>
  );
}
