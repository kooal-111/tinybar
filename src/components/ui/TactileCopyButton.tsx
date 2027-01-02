import { t } from '../../lib/i18n';
import { useCallback, useEffect, useRef, useState } from 'react';
import { CheckIcon, CopyIcon } from './Icons';

export interface TactileCopyButtonProps {
  onCopy: () => Promise<boolean | void> | boolean | void;
  label?: string;
  copiedLabel?: string;
  ariaLabel?: string;
  title?: string;
  variant?: 'default' | 'primary' | 'ghost';
  size?: 'xs' | 'sm' | 'md';
  iconOnly?: boolean;
  disabled?: boolean;
  className?: string;
}

/**
 * Tactile button that morphs its icon from Copy -> Checkmark with a spring pop
 * for 1.4s upon successful clipboard copy.
 */
export default function TactileCopyButton({
  onCopy,
  label = t('Копировать'),
  copiedLabel = t('Скопировано'),
  ariaLabel,
  title,
  variant = 'default',
  size = 'md',
  iconOnly = false,
  disabled = false,
  className,
}: TactileCopyButtonProps) {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
    };
  }, []);

  const handleClick = useCallback(async () => {
    if (disabled) return;
    try {
      const res = await onCopy();
      if (res === false) return;
      setCopied(true);
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
      timerRef.current = window.setTimeout(() => {
        setCopied(false);
        timerRef.current = null;
      }, 1450);
    } catch {
      // Handled by caller toast
    }
  }, [disabled, onCopy]);

  const sizeCls = size === 'sm' ? ' btn-sm' : size === 'xs' ? ' btn-xs' : '';
  const varCls =
    variant === 'primary'
      ? ' btn-primary'
      : variant === 'ghost'
        ? ' btn-ghost'
        : '';

  return (
    <button
      type="button"
      disabled={disabled}
      title={title ?? (copied ? copiedLabel : label)}
      aria-label={ariaLabel ?? (copied ? copiedLabel : label)}
      className={`btn${sizeCls}${varCls} tactile-copy-btn${copied ? ' is-copied' : ''}${
        className ? ` ${className}` : ''
      }`}
      onClick={() => void handleClick()}
    >
      <span className="morph-icon-stack" aria-hidden="true">
        <span className={`morph-icon-layer${copied ? ' hidden' : ' visible'}`}>
          <CopyIcon size={size === 'xs' ? 12.5 : 13.5} />
        </span>
        <span className={`morph-icon-layer check${copied ? ' visible' : ' hidden'}`}>
          <CheckIcon size={size === 'xs' ? 12.5 : 13.5} />
        </span>
      </span>
      {!iconOnly && <span>{copied ? copiedLabel : label}</span>}
    </button>
  );
}
