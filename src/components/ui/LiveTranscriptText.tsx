import { t } from '../../lib/i18n';
interface LiveTranscriptTextProps {
  committed: string;
  partial: string;
  placeholder?: string;
  active?: boolean;
  singleLine?: boolean;
  className?: string;
}

/**
 * Renders live streaming speech recognition with crisp committed text,
 * word-by-word animated partial speech tokens, and a gentle pulsing voice caret.
 */
export default function LiveTranscriptText({
  committed,
  partial,
  placeholder = t('Слушаю… говорите естественно'),
  active = false,
  singleLine = false,
  className,
}: LiveTranscriptTextProps) {
  const cleanCommitted = committed.trim();
  const cleanPartial = partial.trim();
  const partialWords = cleanPartial ? cleanPartial.split(/\s+/) : [];
  const isEmpty = !cleanCommitted && partialWords.length === 0;

  return (
    <div
      className={`live-stream-text${singleLine ? ' single-line' : ''}${
        isEmpty ? ' is-empty' : ''
      }${className ? ` ${className}` : ''}`}
      aria-live="polite"
    >
      {isEmpty ? (
        <span className="live-stream-placeholder">{placeholder}</span>
      ) : (
        <>
          {cleanCommitted && (
            <span className="live-stream-committed">{cleanCommitted}</span>
          )}
          {cleanCommitted && partialWords.length > 0 && ' '}
          {partialWords.map((word, idx) => (
            <span key={`${idx}-${word}`} className="live-stream-word">
              {word}
              {idx < partialWords.length - 1 ? ' ' : ''}
            </span>
          ))}
        </>
      )}
      {active && <span className="live-voice-caret" aria-hidden="true" />}
    </div>
  );
}
