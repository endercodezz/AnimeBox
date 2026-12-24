import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from 'react'

type Art = { src: string | null; full: boolean }
const Context = createContext<(change: (old: Art) => Art) => void>(() => {})

/**
 * Арт за стеклом. `full` ставит постер справа во всю высоту окна, иначе от него остаётся только цвет.
 * Пока адрес неизвестен (undefined), остаётся прежний арт.
 */
export function useArt(src: string | null | undefined, full = false) {
  const change = useContext(Context)
  useEffect(() => change((old) => ({ src: src === undefined ? old.src : src, full })), [change, src, full])
}

export function Stage({ children }: { children: ReactNode }) {
  const [art, setArt] = useState<Art>({ src: null, full: false })
  const [layers, setLayers] = useState<{ key: number; src: string | null }[]>([])
  const count = useRef(0)
  useEffect(() => {
    count.current += 1
    const layer = { key: count.current, src: art.src }
    setLayers((old) => (old.at(-1)?.src === layer.src && old.length ? old : [...old, layer]))
  }, [art.src])
  return (
    <Context.Provider value={setArt}>
      <div className="stage" data-full={art.full} aria-hidden>
        {layers.map(({ key, src }) => (
          <Layer key={key} src={src} onShown={() => setLayers((old) => old.filter((layer) => layer.key >= key))} />
        ))}
      </div>
      {children}
    </Context.Provider>
  )
}

function Layer({ src, onShown }: { src: string | null; onShown: () => void }) {
  const [ready, setReady] = useState(src === null)
  const [broken, setBroken] = useState(false)
  return (
    <div className="layer" data-ready={ready} onTransitionEnd={(e) => e.target === e.currentTarget && onShown()}>
      {src && !broken && (
        <>
          <img
            className="wash"
            src={src}
            alt=""
            referrerPolicy="no-referrer"
            onLoad={() => setReady(true)}
            onError={() => {
              setBroken(true)
              setReady(true)
            }}
          />
          <img className="art" src={src} alt="" referrerPolicy="no-referrer" />
        </>
      )}
    </div>
  )
}
