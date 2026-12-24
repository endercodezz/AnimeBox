import { createContext, useCallback, useContext, useState, type ButtonHTMLAttributes, type ReactNode } from 'react'

const paths = {
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14Zm5 12 4 4',
  home: 'm4 11 8-7 8 7v8a1 1 0 0 1-1 1h-4v-6H9v6H5a1 1 0 0 1-1-1z',
  library: 'M5 4v16M10 4v16M14.5 4.8l4.5 15',
  download: 'M12 4v11m0 0 4.5-4.5M12 15l-4.5-4.5M5 20h14',
  settings:
    'M12 6a6 6 0 1 0 0 12 6 6 0 0 0 0-12Zm0 4a2 2 0 1 0 0 4 2 2 0 0 0 0-4ZM12 6V3.5M12 18v2.5M6 12H3.5M18 12h2.5M7.8 7.8 6 6M16.2 7.8 18 6M7.8 16.2 6 18M16.2 16.2 18 18',
  play: 'M8 5.5v13l11-6.5z',
  pause: 'M8 5v14M16 5v14',
  back: 'M15 5l-7 7 7 7',
  next: 'M6 5.5v13l9-6.5zM18 5v14',
  close: 'M6 6l12 12M18 6 6 18',
  check: 'm5 12.5 4.5 4.5L19 7.5',
  retry: 'M19 12a7 7 0 1 1-2-4.9M19 4v4h-4',
  trash: 'M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13',
  volume: 'M4 10v4h3.5L12 18V6L7.5 10zM15.5 9.5a3.5 3.5 0 0 1 0 5M18 7a7 7 0 0 1 0 10',
  mute: 'M4 10v4h3.5L12 18V6L7.5 10zM16 9.5l5 5M21 9.5l-5 5',
  fullscreen: 'M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5',
  voice: 'M12 4a3 3 0 0 0-3 3v4a3 3 0 0 0 6 0V7a3 3 0 0 0-3-3ZM6 11a6 6 0 0 0 12 0M12 17v3',
}
export type IconName = keyof typeof paths

export function Icon({ name, size = 20 }: { name: IconName; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill={name === 'play' || name === 'next' ? 'currentColor' : 'none'}
      stroke="currentColor"
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      <path d={paths[name]} />
    </svg>
  )
}

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement> & { icon?: IconName; main?: boolean }

export function Button({ icon, main, children, className = '', ...rest }: ButtonProps) {
  return (
    <button type="button" className={`button ${main ? 'button-main' : ''} ${className}`} {...rest}>
      {icon && <Icon name={icon} size={18} />}
      {children}
    </button>
  )
}

export function IconButton({ icon, label, className = '', ...rest }: ButtonProps & { icon: IconName; label: string }) {
  return (
    <button type="button" className={`icon-button ${className}`} aria-label={label} title={label} {...rest}>
      <Icon name={icon} />
    </button>
  )
}

export function Poster({ src, title }: { src: string | null; title: string }) {
  const [broken, setBroken] = useState<string | null>(null)
  if (!src || broken === src) return <div className="poster poster-empty">{title.slice(0, 1)}</div>
  return <img className="poster" src={src} alt="" loading="lazy" referrerPolicy="no-referrer" onError={() => setBroken(src)} />
}

/** Название тайтла крупно. Длинное набираем мельче, чтобы хватало трёх строк. */
export const Name = ({ text }: { text: string }) => <h1 className={text.length > 22 ? 'name name-long' : 'name'}>{text}</h1>

export const Bar = ({ value }: { value: number }) => (
  <div className="bar">
    <i style={{ width: `${Math.min(1, Math.max(0, value)) * 100}%` }} />
  </div>
)

export const Spinner = ({ text }: { text?: string }) =>
  text ? (
    <div className="waiting" role="status">
      <div className="spinner" />
      <p>{text}</p>
    </div>
  ) : (
    <div className="spinner" role="status" aria-label="Загрузка" />
  )

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="glass empty">
      <h1>{title}</h1>
      {children}
    </div>
  )
}

export const Failure = ({ text, retry }: { text: string; retry: () => void }) => (
  <Empty title="Не получилось загрузить">
    <p className="first-up">{text}</p>
    <Button icon="retry" onClick={retry}>
      Попробовать ещё раз
    </Button>
  </Empty>
)

const ToastContext = createContext<(text: string) => void>(() => {})
export const useToast = () => useContext(ToastContext)

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toast, setToast] = useState<{ text: string; key: number } | null>(null)
  const show = useCallback((text: string) => {
    const key = Date.now()
    setToast({ text, key })
    setTimeout(() => setToast((old) => (old?.key === key ? null : old)), 4500)
  }, [])
  return (
    <ToastContext.Provider value={show}>
      {children}
      <div aria-live="polite">
        {toast && (
          <div key={toast.key} className="glass toast first-up">
            {toast.text}
          </div>
        )}
      </div>
    </ToastContext.Provider>
  )
}
