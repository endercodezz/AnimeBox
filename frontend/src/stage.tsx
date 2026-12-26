import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from 'react'

type Art = string | null
const Context = createContext<(art: Art) => void>(() => {})

/** Ставит постер справа во всю высоту окна. Страницы без этого вызова занимают окно целиком. */
export function useArt(src: Art | undefined) {
  const show = useContext(Context)
  useEffect(() => {
    if (src !== undefined) show(src)
  }, [show, src])
  useEffect(() => () => show(null), [show])
}

export function Stage({ children }: { children: ReactNode }) {
  const [art, setArt] = useState<Art>(null)
  const [layers, setLayers] = useState<{ key: number; src: string }[]>([])
  const count = useRef(0)
  const place = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const onMove = (event: PointerEvent) => {
      place.current?.style.setProperty('--x', String(event.clientX / innerWidth - 0.5))
      place.current?.style.setProperty('--y', String(event.clientY / innerHeight - 0.5))
    }
    addEventListener('pointermove', onMove, { passive: true })
    return () => removeEventListener('pointermove', onMove)
  }, [])
  useEffect(() => {
    if (!art) {
      // Панель уехала: картинка в памяти больше не нужна.
      const timer = setTimeout(() => setLayers([]), 1000)
      return () => clearTimeout(timer)
    }
    count.current += 1
    const layer = { key: count.current, src: art }
    // Больше двух не держим: если картинка не загрузилась, прежнюю убрать некому.
    setLayers((old) => (old.at(-1)?.src === art ? old : [...old.slice(-1), layer]))
  }, [art])
  return (
    <Context.Provider value={setArt}>
      <div ref={place} className="stage" data-shown={!!art} aria-hidden>
        {layers.map(({ key, src }) => (
          <Layer key={key} src={src} onShown={() => setLayers((old) => old.filter((layer) => layer.key >= key))} />
        ))}
      </div>
      {children}
    </Context.Provider>
  )
}

/** Прежний арт остаётся внизу, пока новый не загрузится и не проявится целиком. */
function Layer({ src, onShown }: { src: string; onShown: () => void }) {
  const [ready, setReady] = useState(false)
  return (
    <img
      className="art"
      src={src}
      alt=""
      referrerPolicy="no-referrer"
      data-ready={ready}
      onLoad={() => setReady(true)}
      onTransitionEnd={(e) => e.propertyName === 'opacity' && onShown()}
    />
  )
}
