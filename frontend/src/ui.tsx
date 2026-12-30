import { createContext, isValidElement, useCallback, useContext, useEffect, useId, useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { api, fileUrl, type FreshShelf } from './api'
import { titleLink } from './links'
import { useDrop } from './liquid'
import { drawSharp } from './sharp'

const paths = {
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14Zm5 12 4 4',
  home: 'm4 11 8-7 8 7v8a1 1 0 0 1-1 1h-4v-6H9v6H5a1 1 0 0 1-1-1z',
  lists: 'M7 4h10a1 1 0 0 1 1 1v15l-6-4-6 4V5a1 1 0 0 1 1-1z',
  library: 'M4 7.5 12 4l8 3.5v9L12 20l-8-3.5zM4 7.5l8 3.5 8-3.5M12 11v9',
  download: 'M12 4v11m0 0 4.5-4.5M12 15l-4.5-4.5M5 20h14',
  settings: 'M4 8h9M19 8h1M4 16h1M11 16h9M16 5.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5ZM8 13.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5Z',
  play: 'M8 5.5v13l11-6.5z',
  pause: 'M8 5v14M16 5v14',
  back: 'M15 5l-7 7 7 7',
  next: 'M6 5.5v13l9-6.5zM18 5v14',
  previous: 'M18 5.5v13L9 12zM6 5v14',
  down: 'm7 10 5 5 5-5',
  right: 'm10 7 5 5-5 5',
  close: 'M6 6l12 12M18 6 6 18',
  check: 'm5 12.5 4.5 4.5L19 7.5',
  retry: 'M19 12a7 7 0 1 1-2-4.9M19 4v4h-4',
  trash: 'M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13',
  volume: 'M4 10v4h3.5L12 18V6L7.5 10zM15.5 9.5a3.5 3.5 0 0 1 0 5M18 7a7 7 0 0 1 0 10',
  mute: 'M4 10v4h3.5L12 18V6L7.5 10zM16 9.5l5 5M21 9.5l-5 5',
  fullscreen: 'M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5',
  people: 'M9 5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7ZM3 19.5a6 6 0 0 1 12 0M16 5.4a3.5 3.5 0 0 1 0 6.2M17.5 14.2a6 6 0 0 1 3.5 5.3',
  chat: 'M5 5h14a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-6l-5 4v-4H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z',
  gather: 'M12 4v16M3 12h5.5M6 9l3 3-3 3M21 12h-5.5M18 9l-3 3 3 3',
  episodes: 'M5 5h5v5H5zM14 5h5v5h-5zM5 14h5v5H5zM14 14h5v5h-5z',
  file: 'M13 4H7a1 1 0 0 0-1 1v14a1 1 0 0 0 1 1h10a1 1 0 0 0 1-1V9zM13 4v5h5',
  swap: 'M5 9h13m0 0-3.5-3.5M18 9l-3.5 3.5M19 15H6m0 0 3.5-3.5M6 15l3.5 3.5',
  send: 'M12 19V5m0 0-6 6m6-6 6 6',
  globe: 'M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16ZM4 12h16M12 4c5 5 5 11 0 16M12 4c-5 5-5 11 0 16',
  star: 'm12 4 2.4 5 5.6.8-4 3.9.9 5.5-4.9-2.6-4.9 2.6.9-5.5-4-3.9 5.6-.8z',
  voice: 'M12 4a3 3 0 0 0-3 3v4a3 3 0 0 0 6 0V7a3 3 0 0 0-3-3ZM6 11a6 6 0 0 0 12 0M12 17v3',
}
export type IconName = keyof typeof paths

export function Icon({ name, size = 20 }: { name: IconName; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill={name === 'play' || name === 'next' || name === 'previous' ? 'currentColor' : 'none'}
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
  const [image, setImage] = useState<HTMLImageElement | null>(null)
  if (!src || broken === src) return <div className="poster poster-empty">{title.slice(0, 1)}</div>
  if (image?.dataset.of === src) return <SharpImage image={image} />
  return <img key={src} className="poster" src={src} data-of={src} alt="" loading="lazy" referrerPolicy="no-referrer" onLoad={(event) => setImage(event.currentTarget)} onError={() => setBroken(src)} />
}

function SharpImage({ image }: { image: HTMLImageElement }) {
  const ref = useRef<HTMLCanvasElement>(null)
  useLayoutEffect(() => {
    const canvas = ref.current
    if (!canvas) return
    delete canvas.dataset.drawn
    drawSharp(image, canvas)
    // Пока окно тянут за край, картинку растягивает браузер, перерисовываем в конце.
    let timer = 0
    const observer = new ResizeObserver(() => {
      clearTimeout(timer)
      timer = window.setTimeout(() => drawSharp(image, canvas), 120)
    })
    observer.observe(canvas)
    return () => {
      clearTimeout(timer)
      observer.disconnect()
    }
  }, [image])
  return <canvas ref={ref} className="poster" aria-hidden />
}

/** Что показали первым, то и остаётся до закрытия программы: рисунок на сайте и на Shikimori бывает разный. */
const arts = new Map<string, Promise<string | null>>()

function findArt(title: string, original: string | null, year: number | null) {
  // У ремейка бывает то же название, но другой постер.
  const key = `${title}#${year}`
  let art = arts.get(key)
  if (!art) {
    art = api.art(title, original, year).then((file) => file && fileUrl(file), () => null)
    arts.set(key, art)
  }
  return art
}

/** Постер для больших мест: крупный, если он уже скачан, иначе тот, что на сайте. */
export function LargePoster({ src, title, original = null, year = null }: { src: string | null; title: string; original?: string | null; year?: number | null }) {
  const [art, setArt] = useState<{ key: string; url: string | null } | null>(null)
  const key = `${title}#${year}`
  useEffect(() => {
    let gone = false
    void findArt(title, original, year).then((url) => gone || setArt({ key, url }))
    return () => {
      gone = true
    }
  }, [key, title, original, year])
  // Ответ приходит с диска, поэтому ждать почти нечего.
  return art?.key === key ? <Poster src={art.url ?? src} title={title} /> : <div className="poster" />
}

/** Заголовок раздела: сколько всего и действия — в одной строке, чтобы не отнимать место у постеров. */
export const Top = ({ title, note, children }: { title: string; note?: ReactNode; children?: ReactNode }) => (
  <header className="top">
    <div>
      <h1>{title}</h1>
      {note && <p className="muted">{note}</p>}
    </div>
    {children && <div className="row">{children}</div>}
  </header>
)

/** Карточка аниме. С `play` серию можно включить сразу, не открывая страницу. */
export const Card = ({ to, poster, title, play, children }: { to: string; poster: string | null; title: string; play?: { to: string; label: string }; children?: ReactNode }) => (
  <article className="card">
    <div className="card-art">
      <Link to={to} tabIndex={-1} aria-hidden>
        <Poster src={poster} title={title} />
      </Link>
      {play && (
        <Link className="card-play" to={play.to} aria-label={`${title}: ${play.label}`} title={play.label}>
          <Icon name="play" />
        </Link>
      )}
    </div>
    <Link to={to}>
      <h3>{title}</h3>
    </Link>
    {children}
  </article>
)

/** Страница тайтла: постер слева остаётся на месте, пока листают серии. */
export const Covered = ({ poster, children }: { poster: ReactNode; children: ReactNode }) => (
  <div className="covered">
    {poster}
    <div className="title">{children}</div>
  </div>
)

/** Длинное название набираем мельче, чтобы хватало трёх строк. */
export const Name = ({ text }: { text: string }) => <h1 className={text.length > 26 ? 'name name-long' : 'name'}>{text}</h1>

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
    <div className="empty">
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
          <div key={toast.key} className="toast first-up">
            {toast.text}
          </div>
        )}
      </div>
    </ToastContext.Provider>
  )
}

export function Line({ title, note, children }: { title: string; note?: string; children: ReactNode }) {
  // Подпись списка не делаем `label`: щелчок по пункту снова открыл бы список.
  const Box = isValidElement(children) && children.type === 'input' ? 'label' : 'div'
  return (
    <Box className="setting">
      <span>
        <b>{title}</b>
        {note && <small className="muted">{note}</small>}
      </span>
      {children}
    </Box>
  )
}

export type Option<T> = { value: T; name: string; count?: number }

/** Переключатель, по которому перетекает капля. */
export function Tabs<T extends string | number | null>({ label, value, options, onChange }: { label: string; value: T; options: Option<T>[]; onChange: (value: T) => void }) {
  const { box, drop } = useDrop<HTMLDivElement>(value)
  return (
    <div className="tabs" role="group" aria-label={label}>
      <div ref={box} className="slots">
        <i ref={drop} className="drop" />
        {options.map((option) => (
          <button key={String(option.value)} type="button" className="tab" aria-pressed={option.value === value} onClick={() => onChange(option.value)}>
            {option.name}
            {option.count !== undefined && <small>{option.count}</small>}
          </button>
        ))}
      </div>
    </div>
  )
}

/** Список выбора. Системный выглядит чужим и не умеет раскрываться плавно. */
export function Select<T extends string | number>({ label, value, options, onChange, icon, placeholder }: { label: string; value: T; options: Option<T>[]; onChange: (value: T) => void; icon?: IconName; placeholder?: string }) {
  const [open, setOpen] = useState(false)
  const [active, setActive] = useState(0)
  const [up, setUp] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  const id = useId()
  const current = options.find((option) => option.value === value)

  useEffect(() => {
    if (!open) return
    const away = (event: PointerEvent) => !box.current?.contains(event.target as Node) && setOpen(false)
    addEventListener('pointerdown', away)
    return () => removeEventListener('pointerdown', away)
  }, [open])
  useEffect(() => {
    if (open) document.getElementById(`${id}-${active}`)?.scrollIntoView({ block: 'nearest' })
  }, [open, active, id])

  const show = () => {
    const place = box.current?.getBoundingClientRect()
    const below = place ? innerHeight - place.bottom : 0
    setUp(!!place && below < 340 && place.top > below)
    setActive(Math.max(0, options.findIndex((option) => option.value === value)))
    setOpen(true)
  }
  const pick = (option: Option<T> | undefined) => {
    setOpen(false)
    if (option && option.value !== value) onChange(option.value)
  }
  const onKey = (event: React.KeyboardEvent) => {
    const moves: Record<string, number> = { ArrowDown: active + 1, ArrowUp: active - 1, Home: 0, End: options.length - 1 }
    if (event.key in moves) {
      if (open) setActive(Math.min(options.length - 1, Math.max(0, moves[event.key])))
      else show()
    } else if (event.key === 'Enter' || event.key === ' ') {
      if (open) pick(options[active])
      else show()
    } else if (event.key === 'Escape' && open) setOpen(false)
    else {
      if (event.key === 'Tab') setOpen(false)
      return
    }
    // В плеере эти же клавиши управляют видео.
    event.preventDefault()
    event.stopPropagation()
  }
  return (
    <div className="select" ref={box}>
      <button
        type="button"
        className="select-button"
        role="combobox"
        aria-label={label}
        aria-expanded={open}
        aria-controls={`${id}-list`}
        aria-activedescendant={open ? `${id}-${active}` : undefined}
        onClick={() => (open ? setOpen(false) : show())}
        onKeyDown={onKey}
      >
        {icon && <Icon name={icon} size={18} />}
        <span>{current?.name ?? placeholder ?? label}</span>
        <Icon name="down" size={18} />
      </button>
      {open && (
        <div id={`${id}-list`} className="menu" data-up={up} role="listbox" aria-label={label}>
          {options.map((option, index) => (
            <div
              key={option.value}
              id={`${id}-${index}`}
              role="option"
              aria-selected={option.value === value}
              data-active={index === active}
              onPointerMove={() => setActive(index)}
              onClick={() => pick(option)}
            >
              <span>{option.name}</span>
              {option.value === value && <Icon name="check" size={18} />}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

// Те же отступы, что у .shelf в style.css, и наименьшая ширина карточки.
const SHELF_PAD = 10
const SHELF_GAP = 16
const SHELF_CARD = 160

/** Полка постеров. Колесо мыши листает страницу, поэтому вбок ведут стрелки. */
export function Shelf({ title, aside, children }: { title: string; aside?: ReactNode; children: ReactNode }) {
  const row = useRef<HTMLDivElement>(null)
  const [edge, setEdge] = useState({ start: true, end: true })
  const look = useCallback(() => {
    const box = row.current
    if (!box) return
    // Карточки чуть растягиваем, чтобы на полку вставало целое число и крайняя не обрезалась.
    box.style.setProperty('--fit', String(Math.max(1, Math.floor((box.clientWidth - SHELF_PAD * 2 + SHELF_GAP) / (SHELF_CARD + SHELF_GAP)))))
    setEdge({ start: box.scrollLeft < 4, end: box.scrollLeft + box.clientWidth > box.scrollWidth - 4 })
  }, [])
  useEffect(() => {
    look()
    const sizes = new ResizeObserver(look)
    if (row.current) sizes.observe(row.current)
    return () => sizes.disconnect()
  }, [look, children])
  const turn = (side: number) => row.current?.scrollBy({ left: side * (row.current.clientWidth - SHELF_PAD * 2 + SHELF_GAP), behavior: 'smooth' })
  return (
    <section>
      <div className="shelf-top">
        <h2>{title}</h2>
        {aside}
        {!(edge.start && edge.end) && (
          <div className="shelf-turn">
            <IconButton icon="back" label="Назад" disabled={edge.start} onClick={() => turn(-1)} />
            <IconButton className="flip" icon="back" label="Вперёд" disabled={edge.end} onClick={() => turn(1)} />
          </div>
        )}
      </div>
      <div ref={row} className="shelf" onScroll={look}>
        {children}
      </div>
    </section>
  )
}

/** Полки с сайтов: новые серии, лучшее, сезон. */
export const FreshShelves = ({ shelves }: { shelves: FreshShelf[] }) =>
  shelves.map((shelf) => (
    <Shelf key={shelf.name} title={shelf.name}>
      {shelf.items.map((item) => (
        <Card key={item.id} to={titleLink(item.id)} poster={item.poster} title={item.title}>
          <p className="muted">{item.episode === null ? [item.year, item.kind].filter(Boolean).join(', ') : `Серия ${item.episode}`}</p>
        </Card>
      ))}
    </Shelf>
  ))

/** Окно поверх страницы. Закрывается кнопкой, Esc или щелчком мимо. */
export function Dialog({ title, close, actions, children }: { title: string; close: () => void; actions?: ReactNode; children: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const id = useId()
  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal()
  }, [])
  const outside = (event: React.PointerEvent) => {
    const box = dialog.current!.getBoundingClientRect()
    return event.clientX < box.left || event.clientX > box.right || event.clientY < box.top || event.clientY > box.bottom
  }
  return (
    <dialog ref={dialog} className="news" aria-labelledby={id} onClose={close} onPointerDown={(event) => event.target === dialog.current && outside(event) && dialog.current.close()}>
      <h1 id={id}>{title}</h1>
      {/* Окно отдаёт фокус тексту: его сразу можно листать стрелками. */}
      <div className="news-text" tabIndex={0}>
        {children}
      </div>
      <div className="row">
        {actions}
        <Button main={!actions} onClick={() => dialog.current?.close()}>
          {actions ? 'Закрыть' : 'Понятно'}
        </Button>
      </div>
    </dialog>
  )
}
