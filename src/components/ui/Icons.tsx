import type { SVGProps } from 'react';

export interface IconProps extends SVGProps<SVGSVGElement> {
  size?: number;
}

function baseProps(size: number, props: IconProps) {
  const { size: _s, ...rest } = props;
  return {
    width: size,
    height: size,
    viewBox: '0 0 16 16',
    fill: 'none',
    stroke: 'currentColor',
    strokeWidth: 1.55,
    strokeLinecap: 'round' as const,
    strokeLinejoin: 'round' as const,
    'aria-hidden': true as const,
    ...rest,
  };
}

export function MicIcon({ size = 16, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <rect x="5.5" y="1.75" width="5" height="8.25" rx="2.5" />
      <path d="M3.25 7.5a4.75 4.75 0 0 0 9.5 0M8 12.25v2.25M5.5 14.5h5" />
    </svg>
  );
}

export function StopSquareIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)} fill="currentColor" stroke="none">
      <rect x="3.25" y="3.25" width="9.5" height="9.5" rx="2.4" />
    </svg>
  );
}

export function TranslateIcon({ size = 16, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M2 3.5h7M5.5 2v1.5M3.5 3.5c.3 2.5 1.8 4.6 4.2 5.8M7.5 3.5c-.5 2.3-2 4.4-4.5 5.8" />
      <path d="M8.75 14l2.6-6.5L14 14M9.65 12h3.45" />
    </svg>
  );
}

export function MediaWaveIcon({ size = 16, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <rect x="1.75" y="2.25" width="12.5" height="11.5" rx="2.5" />
      <path d="M5 8v.01M7 5.75v4.5M9 6.75v2.5M11 5.25v5.5" />
    </svg>
  );
}

export function HistoryClockIcon({ size = 16, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <circle cx="8" cy="8" r="6" />
      <path d="M8 4.75V8l2.35 1.5" />
    </svg>
  );
}

export function SlidersIcon({ size = 16, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M2.25 4.25h11.5M2.25 8h11.5M2.25 11.75h11.5" />
      <circle cx="5.5" cy="4.25" r="1.55" fill="var(--card-bg)" />
      <circle cx="10.75" cy="8" r="1.55" fill="var(--card-bg)" />
      <circle cx="6.75" cy="11.75" r="1.55" fill="var(--card-bg)" />
    </svg>
  );
}

export function SparklesIcon({ size = 15, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M8 2l1.35 3.4L12.75 6.75l-3.4 1.35L8 11.5 6.65 8.1 3.25 6.75l3.4-1.35L8 2z" />
      <path d="M12.75 11.25l.55 1.45 1.45.55-1.45.55-.55 1.45-.55-1.45-1.45-.55 1.45-.55.55-1.45z" />
    </svg>
  );
}

export function CopyIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.8" />
      <path d="M10.5 5.5V3.8A1.3 1.3 0 0 0 9.2 2.5H3.8A1.3 1.3 0 0 0 2.5 3.8v5.4a1.3 1.3 0 0 0 1.3 1.3h1.7" />
    </svg>
  );
}

export function CheckIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)} strokeWidth={1.85}>
      <path d="M3 8.35l3.2 3.15L13 4.5" />
    </svg>
  );
}

export function SwapIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M3 5.5h9.5M10 3l2.75 2.5L10 8" />
      <path d="M13 10.5H3.5M6 8l-2.75 2.5L6 13" />
    </svg>
  );
}

export function PasteArrowIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M3.25 8h8.75M8.75 4.5L12.25 8l-3.5 3.5" />
      <path d="M13.5 3.5v9" />
    </svg>
  );
}

export function SearchIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <circle cx="7.2" cy="7.2" r="4.45" />
      <path d="M10.55 10.55L13.5 13.5" />
    </svg>
  );
}

export function PinIcon({ size = 13, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M9.75 2.5l3.75 3.75-2.1 1.4-.9 3.1-3.75-3.75 3.1-.9 1.4-2.1z" />
      <path d="M6.5 9.5L2.75 13.25" />
    </svg>
  );
}

export function TrashIcon({ size = 13.5, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M2.75 4.5h10.5M6 4.5V3.1a.85.85 0 0 1 .85-.85h2.3a.85.85 0 0 1 .85.85V4.5" />
      <path d="M4.25 4.5l.65 8.2a1.3 1.3 0 0 0 1.3 1.2h3.6a1.3 1.3 0 0 0 1.3-1.2l.65-8.2" />
    </svg>
  );
}

export function CrosshairOcrIcon({ size = 15, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M2.25 5.25v-2.5a.5.5 0 0 1 .5-.5h2.5M10.75 2.25h2.5a.5.5 0 0 1 .5.5v2.5M13.75 10.75v2.5a.5.5 0 0 1-.5.5h-2.5M5.25 13.75h-2.5a.5.5 0 0 1-.5-.5v-2.5" />
      <path d="M5.75 8h4.5M8 5.75v4.5" />
    </svg>
  );
}

export function SubtitlesCcIcon({ size = 15, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <rect x="1.75" y="3" width="12.5" height="10" rx="2.2" />
      <path d="M6.8 6.6a1.65 1.65 0 1 0 0 2.8M11.4 6.6a1.65 1.65 0 1 0 0 2.8" />
    </svg>
  );
}

export function VolumeCueIcon({ size = 15, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M2.5 6.25h2.4L8.25 3.5v9L4.9 9.75H2.5a.75.75 0 0 1-.75-.75V7a.75.75 0 0 1 .75-.75z" />
      <path d="M10.75 5.75a3.2 3.2 0 0 1 0 4.5M12.6 4a5.6 5.6 0 0 1 0 8" />
    </svg>
  );
}

export function SunIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <circle cx="8" cy="8" r="2.9" />
      <path d="M8 1.75v1.5M8 12.75v1.5M1.75 8h1.5M12.75 8h1.5M3.58 3.58l1.06 1.06M11.36 11.36l1.06 1.06M12.42 3.58l-1.06 1.06M4.64 11.36l-1.06 1.06" />
    </svg>
  );
}

export function MoonIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M12.8 10.1A5.35 5.35 0 0 1 5.9 3.2a5.35 5.35 0 1 0 6.9 6.9z" />
    </svg>
  );
}

export function LaptopSystemIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <rect x="2.75" y="3.25" width="10.5" height="7.25" rx="1.2" />
      <path d="M1.5 12.5h13" />
    </svg>
  );
}

export function DownloadIcon({ size = 14, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M8 2.5v7.25M5.25 7.25L8 10l2.75-2.75M3 13h10" />
    </svg>
  );
}

export function UploadFileIcon({ size = 20, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M9.5 2.25H4.75A1.5 1.5 0 0 0 3.25 3.75v8.5a1.5 1.5 0 0 0 1.5 1.5h6.5a1.5 1.5 0 0 0 1.5-1.5V5.5L9.5 2.25z" />
      <path d="M9.25 2.5v3.25h3.25M8 11V7.25M6.35 8.75L8 7.1l1.65 1.65" />
    </svg>
  );
}

export function LockClickThroughIcon({ size = 13.5, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <rect x="3.25" y="7" width="9.5" height="6.5" rx="1.6" />
      <path d="M5.25 7V5a2.75 2.75 0 0 1 5.5 0v2" />
    </svg>
  );
}

export function PauseIcon({ size = 13.5, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)} fill="currentColor" stroke="none">
      <rect x="4" y="3.25" width="2.75" height="9.5" rx="1" />
      <rect x="9.25" y="3.25" width="2.75" height="9.5" rx="1" />
    </svg>
  );
}

export function PlayIcon({ size = 13.5, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)} fill="currentColor" stroke="none">
      <path d="M4.5 3.3a.8.8 0 0 1 1.22-.68l7 4.7a.8.8 0 0 1 0 1.36l-7 4.7A.8.8 0 0 1 4.5 12.7V3.3z" />
    </svg>
  );
}

export function CloseIcon({ size = 13.5, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M3.75 3.75l8.5 8.5M12.25 3.75l-8.5 8.5" />
    </svg>
  );
}

export function BoltRamIcon({ size = 13, ...props }: IconProps) {
  return (
    <svg {...baseProps(size, props)}>
      <path d="M8.75 2L4 8.75h3.6L7.25 14 12 7.25H8.4L8.75 2z" />
    </svg>
  );
}
