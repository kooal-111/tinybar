import { useId, useLayoutEffect, useRef, useState } from 'react';
import type { CSSProperties, KeyboardEvent } from 'react';
import { createPortal } from 'react-dom';
import { locale, t } from '../../lib/i18n';
import { CheckIcon, SearchIcon } from './Icons';
import './TinySelect.css';

interface Choice {
  code: string;
  label: string;
  short?: string;
  lang?: string;
}

interface TinySelectProps {
  id?: string;
  label: string;
  disabled?: boolean;
  value: string;
  onChange: (value: string) => void;
  options: readonly Choice[];
  compact?: boolean;
  style?: CSSProperties;
}

function fold(text: string) {
  return text.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '');
}

const searchText = {
  ru: ['Поиск…', 'Ничего не найдено'],
  en: ['Search…', 'No results'],
  de: ['Suchen…', 'Keine Treffer'],
  es: ['Buscar…', 'Sin resultados'],
  zh: ['搜索…', '未找到结果'],
};

/** Reposition only while mounted. Scrolling the options should not move the anchor. */
function place(button: HTMLElement, panel: HTMLElement) {
  const rect = button.getBoundingClientRect();
  const gutter = 6;
  panel.style.maxHeight = '';
  panel.style.minWidth = Math.min(window.innerWidth - gutter * 2, Math.max(rect.width, 172)) + 'px';
  const desired = panel.offsetHeight;
  const spaceBelow = window.innerHeight - rect.bottom - gutter * 2;
  const spaceAbove = rect.top - gutter * 2;
  const up = spaceBelow < desired && spaceAbove > spaceBelow;
  const available = up ? spaceAbove : spaceBelow;
  // For a very short window, use the whole viewport rather than hiding the options.
  const cover = available < Math.min(desired, 120);
  panel.style.maxHeight = (cover ? window.innerHeight - gutter * 2 : available) + 'px';
  panel.style.left = Math.max(gutter, Math.min(rect.left, window.innerWidth - panel.offsetWidth - gutter)) + 'px';
  panel.style.top = (cover ? gutter : up ? rect.top - panel.offsetHeight - gutter : rect.bottom + gutter) + 'px';
  panel.style.transformOrigin = up ? 'bottom' : 'top';
}

export default function TinySelect({ id, label, value, options, disabled, onChange, compact, style }: TinySelectProps) {
  const listId = useId();
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const prefix = useRef({ text: '', time: 0 });
  const [expanded, setExpanded] = useState(false);
  const [query, setQuery] = useState('');
  const [cursor, setCursor] = useState(0);
  const open = expanded && !disabled;
  const searchable = options.length >= 12;
  const selected = options.findIndex(item => item.code === value);
  const current = options[selected];
  const needle = open && searchable && fold(query.trim());
  const items = needle
    ? options.filter(item => fold(item.label + ' ' + item.code + ' ' + (item.short ?? '')).includes(needle))
    : options;
  const active = Math.min(cursor, items.length - 1);
  const activeId = open && active >= 0 ? listId + '-' + active : undefined;
  const [placeholder, noResults] = searchText[locale()];

  function show(index = selected, text = '') {
    prefix.current.text = '';
    setQuery(text);
    setCursor(Math.max(0, index));
    setExpanded(true);
  }

  function close() {
    setExpanded(false);
    button.current?.focus({ preventScroll: true });
  }

  function choose(item: Choice) {
    close();
    if (item.code !== value) onChange(item.code);
  }

  useLayoutEffect(() => {
    if (!expanded) return;
    const anchor = button.current;
    const menu = panel.current;
    if (!anchor || !menu) {
      setExpanded(false);
      return;
    }
    const dismiss = () => setExpanded(false);
    function outside(e: Event) {
      if (e.target instanceof Node && !anchor?.contains(e.target) && !menu?.contains(e.target)) dismiss();
    }
    const reposition = () => {
      const rect = anchor.getBoundingClientRect();
      if (!rect.width || rect.bottom < 0 || rect.top > window.innerHeight) dismiss();
      else place(anchor, menu);
    };
    const scrolled = (e: Event) => {
      if (!(e.target instanceof Node && menu.contains(e.target))) reposition();
    };
    reposition();
    (search.current ?? anchor).focus({ preventScroll: true });
    const observer = new ResizeObserver(reposition);
    observer.observe(anchor);
    window.addEventListener('resize', reposition);
    document.addEventListener('scroll', scrolled, true);
    document.addEventListener('pointerdown', outside, true);
    document.addEventListener('focusin', outside, true);
    document.addEventListener('visibilitychange', dismiss);
    window.addEventListener('blur', dismiss);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', reposition);
      document.removeEventListener('scroll', scrolled, true);
      document.removeEventListener('pointerdown', outside, true);
      document.removeEventListener('focusin', outside, true);
      document.removeEventListener('visibilitychange', dismiss);
      window.removeEventListener('blur', dismiss);
    };
  }, [expanded, disabled, searchable]);

  useLayoutEffect(() => {
    if (!open || !button.current || !panel.current) return;
    // Keep the search field stationary while the list shrinks, even above its anchor.
    const menu = panel.current;
    if (searchable && !query) {
      menu.style.width = '';
      menu.style.height = '';
      menu.style.maxHeight = '';
      menu.style.width = menu.offsetWidth + 'px';
      menu.style.height = menu.offsetHeight + 'px';
    }
    place(button.current, menu);
  }, [open, query, options.length]);

  useLayoutEffect(() => {
    if (!open || active < 0) return;
    list.current?.children[active]?.scrollIntoView({ block: 'nearest' });
  }, [open, active, query]);

  function handleKey(event: KeyboardEvent) {
    if (event.nativeEvent.isComposing || event.ctrlKey || event.metaKey || event.altKey) return;
    const { key } = event;
    if (key === 'Tab') {
      if (open) close();
      return;
    }
    if (key === 'Escape' && open) {
      close();
    } else if (key === 'Enter' || (key === ' ' && event.target !== search.current)) {
      if (!open) show();
      else if (items[active]) choose(items[active]);
    } else if (key === 'Home' || key === 'End') {
      const next = key === 'Home' ? 0 : items.length - 1;
      if (open) setCursor(Math.max(0, next));
      else show(next);
    } else if (key === 'ArrowDown' || key === 'ArrowUp') {
      const step = key === 'ArrowDown' ? 1 : -1;
      if (!open) show(selected < 0 && step < 0 ? items.length - 1 : selected);
      else if (items.length) setCursor((active + step + items.length) % items.length);
    } else if (key.length === 1 && event.target !== search.current) {
      if (searchable) {
        show(0, key);
      } else {
        const now = performance.now();
        const last = prefix.current;
        const char = fold(key);
        const text = !open || now - last.time > 700 || last.text === char ? char : last.text + char;
        const from = (open ? active : selected) + (text === char ? 1 : 0);
        for (let i = 0; i < items.length; i++) {
          const index = (Math.max(0, from) + i) % items.length;
          if (fold(items[index].label).startsWith(text)) {
            if (open) setCursor(index);
            else show(index);
            break;
          }
        }
        prefix.current = { time: now, text };
      }
    } else return;
    event.preventDefault();
    event.stopPropagation();
  }

  return (
    <>
      <button
        ref={button}
        id={id}
        type="button"
        className="select tb-select"
        role="combobox"
        aria-label={label}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-activedescendant={searchable ? undefined : activeId}
        disabled={disabled}
        style={style}
        title={current?.label ?? value}
        onClick={() => open ? close() : show()}
        onKeyDown={handleKey}
      >
        <span lang={current?.lang}>{(compact && current?.short) || current?.label || value}</span>
        <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
          <path d="m2.5 4.5 3.5 3.4 3.5-3.4" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" fill="none" />
        </svg>
      </button>
      {open && createPortal(
        <div ref={panel} className="tb-select-panel" onKeyDown={handleKey}>
          {searchable && (
            <div className="tb-select-filter">
              <SearchIcon size={14} />
              <input
                ref={search}
                className="tb-select-search"
                role="combobox"
                aria-controls={listId}
                aria-autocomplete="list"
                aria-expanded="true"
                aria-activedescendant={activeId}
                aria-label={t('Поиск: {label}', { label })}
                placeholder={placeholder}
                autoComplete="off"
                spellCheck={false}
                value={query}
                onChange={event => {
                  setQuery(event.target.value);
                  setCursor(0);
                }}
              />
            </div>
          )}
          <div id={listId} ref={list} role="listbox" aria-label={label} className="tb-select-list">
            {items.map((item, index) => (
              <div
                role="option"
                aria-selected={value === item.code}
                id={listId + '-' + index}
                key={item.code + '-' + index}
                className={index === active ? 'tb-select-item active' : 'tb-select-item'}
                title={item.label}
                onPointerMove={() => { if (index !== active) setCursor(index); }}
                onMouseDown={e => e.preventDefault()}
                onClick={() => choose(item)}
              >
                <span lang={item.lang}>{item.label}</span>
                {value === item.code && <CheckIcon size={14} aria-hidden="true" />}
              </div>
            ))}
          </div>
          {!items.length && <div role="status" className="tb-select-empty">{noResults}</div>}
        </div>,
        document.body
      )}
    </>
  );
}
