// Line icons on a 20-unit grid, 1.6 stroke.

const paths = {
  home: 'M3.5 9.2 10 3.8l6.5 5.4V16a.8.8 0 0 1-.8.8H12.6v-4.6H7.4v4.6H4.3a.8.8 0 0 1-.8-.8z',
  film: 'M3.5 4.5h13v11h-13zM6.5 4.5v11M13.5 4.5v11M3.5 8h3M3.5 12h3M13.5 8h3M13.5 12h3',
  tv: 'M3 5.5h14v9H3zM7 17.5h6M10 14.5v3',
  tag: 'M3.5 3.5h6.2l7 7-6.2 6.2-7-7zM7 7h.01',
  wand: 'M4 16 13 7M11.5 4.5v-1M15.5 8.5h1M14.3 5.7l.8-.8M8.5 4.8l.6.6M15.2 11.5l-.6-.6',
  upload: 'M10 13.5V3.8M6 7.5l4-3.8 4 3.8M3.5 12.5v3.2c0 .5.3.8.8.8h11.4c.5 0 .8-.3.8-.8v-3.2',
  server: 'M3.5 4h13v5h-13zM3.5 11h13v5h-13zM6.5 6.5h.01M6.5 13.5h.01',
  plus: 'M10 4v12M4 10h12',
  gear: 'M10 12.6a2.6 2.6 0 1 0 0-5.2 2.6 2.6 0 0 0 0 5.2zM10 2.8v2M10 15.2v2M2.8 10h2M15.2 10h2M4.9 4.9l1.4 1.4M13.7 13.7l1.4 1.4M4.9 15.1l1.4-1.4M13.7 6.3l1.4-1.4',
  play: 'M6.5 4.2v11.6L16 10z',
  search: 'M9 15a6 6 0 1 0 0-12 6 6 0 0 0 0 12zM17 17l-3.8-3.8',
  x: 'M5 5l10 10M15 5 5 15',
  check: 'M4.5 10.5 8 14l7.5-8',
  refresh: 'M16 10a6 6 0 1 1-1.8-4.3M16 3.5v3.3h-3.3',
  back: 'M12.5 4.5 7 10l5.5 5.5',
  chevron: 'M8 5l5 5-5 5',
  link: 'M8.5 11.5a3 3 0 0 0 4.2 0l2.6-2.6a3 3 0 0 0-4.2-4.2l-.9.9M11.5 8.5a3 3 0 0 0-4.2 0l-2.6 2.6a3 3 0 0 0 4.2 4.2l.9-.9',
  trash: 'M4 6h12M8 6V4h4v2M5.5 6l.8 10h7.4l.8-10',
  folder: 'M3 5.5h5l1.5 1.8H17v8.2H3z',
  user: 'M10 9.5a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM4 17c.5-3.2 3-5 6-5s5.5 1.8 6 5',
  device: 'M5.5 2.8h9v14.4h-9zM9 14.5h2',
  file: 'M5 2.8h6.5l3.5 3.5v10.9H5zM11.5 2.8v3.5H15',
  spark: 'M10 3v4M10 13v4M3 10h4M13 10h4',
} as const;

export type IconName = keyof typeof paths;

export function Icon({ name, size = 18, className }: { name: IconName; size?: number; className?: string }) {
  return (
    <svg className={`ico ${className ?? ''}`} width={size} height={size} viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={paths[name]} fill={name === 'play' ? 'currentColor' : 'none'} />
    </svg>
  );
}
