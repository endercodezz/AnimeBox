/** Физика стекла: пружины для нажатий, капля под активным пунктом и преломление того, что лежит под стеклом. */
import { useLayoutEffect, useRef, type RefObject } from 'react'
import { nearest, within } from './lib'

const calm = matchMedia('(prefers-reduced-motion: reduce)')

type Spring = { at: number; speed: number; to: number }
const spring = (at: number): Spring => ({ at, speed: 0, to: at })

/** Шаг пружины. `false`, когда она успокоилась. */
export function step(s: Spring, stiffness: number, damping: number, seconds: number, rest = 0.001): boolean {
  // Мелкие шаги: на редких кадрах жёсткая пружина иначе разлетается.
  const parts = Math.max(1, Math.ceil(seconds / 0.004))
  const dt = seconds / parts
  for (let i = 0; i < parts; i++) {
    s.speed += (stiffness * (s.to - s.at) - damping * s.speed) * dt
    s.at += s.speed * dt
  }
  if (Math.abs(s.to - s.at) > rest || Math.abs(s.speed) > rest * 20) return true
  s.at = s.to
  s.speed = 0
  return false
}

/** Вызывает `tick`, пока тот возвращает `true`. */
function animate(tick: (seconds: number) => boolean): () => void {
  let last = performance.now()
  let frame = requestAnimationFrame(function next(now) {
    const seconds = Math.min(0.05, Math.max(0.001, (now - last) / 1000))
    last = now
    if (tick(seconds)) frame = requestAnimationFrame(next)
  })
  return () => cancelAnimationFrame(frame)
}

const PRESSABLE = '.button, .icon-button, .chip, .episode, .tab, .select-button, .watch-skip'

/** Нажатая кнопка сжимается, отпущенная — отскакивает. С места её не сдвинуть. */
export function startPresses(): void {
  const presses = new WeakMap<HTMLElement, { size: Spring; stop: () => void }>()
  let held: HTMLElement | null = null

  const move = (element: HTMLElement, to: number) => {
    const press = presses.get(element) ?? { size: spring(1), stop: () => {} }
    presses.set(element, press)
    press.size.to = to
    press.stop()
    press.stop = animate((seconds) => {
      const moving = step(press.size, 560, 17, seconds)
      // Объём сохраняется: сплющенная по высоте кнопка чуть раздаётся вширь.
      const by = press.size.at - 1
      element.style.scale = moving || to !== 1 ? `${(1 + by * 0.55).toFixed(4)} ${(1 + by * 1.25).toFixed(4)}` : ''
      return moving && element.isConnected
    })
  }
  const release = () => {
    if (held) move(held, 1)
    held = null
  }
  addEventListener('pointerdown', (event) => {
    release()
    if (calm.matches || event.button !== 0 || !(event.target instanceof Element)) return
    const element = event.target.closest<HTMLElement>(PRESSABLE)
    if (!element || element.matches(':disabled')) return
    held = element
    // Широкой кнопке хватает малого сжатия: на глаз важны пиксели, а не проценты.
    move(element, 1 - Math.min(0.14, 10 / Math.max(element.offsetWidth, 40)))
  })
  for (const name of ['pointerup', 'pointercancel', 'blur']) addEventListener(name, release)
  // Ссылки и картинки браузер разрешает утащить мышью. В приложении это ни к чему.
  addEventListener('dragstart', (event) => event.preventDefault())
}

/**
 * Капля под активным пунктом. Передний край бежит быстрее заднего, поэтому по дороге она вытягивается.
 * Каплю можно схватить и перетащить: она тянется за пальцем, а отпущенная долетает до ближайшего пункта.
 * `turn` меняется вместе с активным пунктом.
 */
export function useDrop<Box extends HTMLElement>(turn: unknown): { box: RefObject<Box | null>; drop: RefObject<HTMLElement | null> } {
  const box = useRef<Box>(null)
  const drop = useRef<HTMLElement>(null)
  const place = useRef<() => void>(() => {})
  useLayoutEffect(() => {
    if (!box.current || !drop.current) return
    const attached = attach(box.current, drop.current)
    place.current = attached.place
    return attached.detach
  }, [])
  useLayoutEffect(() => place.current(), [turn])
  return { box, drop }
}

/** С какого сдвига нажатие становится перетаскиванием. */
const DRAG = 4
/** Сколько секунд капля ещё пролетела бы после броска. */
const THROW = 0.12
const FASTEST = 2500

type Grip = {
  pointer: number
  from: number
  offset: number
  width: number
  /** Середина капли под пальцем и её скорость, px/с. */
  center: number
  speed: number
  time: number
  /** Хвост догоняет середину на пружине: от этого капля тянется и покачивается. */
  tail: Spring
  swinging: boolean
}

function attach(area: HTMLElement, blob: HTMLElement): { place: () => void; detach: () => void } {
  let edges: { left: Spring; right: Spring } | null = null
  let grip: Grip | null = null
  let stop = () => {}

  const items = () => [...area.querySelectorAll<HTMLElement>('.tab')]
  const active = () => area.querySelector<HTMLElement>('[aria-current="page"], [aria-pressed="true"]')
  const walls = (): [number, number] => {
    const all = items()
    const last = all[all.length - 1]
    return [all[0].offsetLeft, last.offsetLeft + last.offsetWidth]
  }

  const draw = (left: number, right: number, rest: number) => {
    const [start, end] = walls()
    const [from, to] = within(left, right, start, end)
    const width = Math.max(8, to - from)
    const thin = Math.max(0.72, Math.min(1.08, 1 - (width - rest) / 420))
    blob.style.width = `${width}px`
    blob.style.transform = `translateX(${from}px) scaleY(${thin})`
  }

  const settle = (smooth: boolean, target = active()) => {
    if (grip) return
    blob.style.opacity = target ? '1' : '0'
    stop()
    if (!target) {
      edges = null
      return
    }
    const [left, right] = [target.offsetLeft, target.offsetLeft + target.offsetWidth]
    const rest = right - left
    if (!edges || !smooth || calm.matches) {
      edges = { left: spring(left), right: spring(right) }
      draw(left, right, rest)
      return
    }
    const now = edges
    const forward = left > now.left.at
    now.left.to = left
    now.right.to = right
    stop = animate((seconds) => {
      const moving = [
        step(now.left, forward ? 170 : 420, forward ? 20 : 27, seconds, 0.05),
        step(now.right, forward ? 420 : 170, forward ? 27 : 20, seconds, 0.05),
      ].some(Boolean)
      draw(now.left.at, now.right.at, rest)
      return moving
    })
  }

  const pointer = (event: PointerEvent) => event.clientX - area.getBoundingClientRect().left + area.scrollLeft
  const down = (event: PointerEvent) => {
    const target = active()
    if (event.button !== 0 || grip || !target || !(event.target instanceof Node) || !target.contains(event.target)) return
    // Список, который не поместился, листают пальцем: там каплю не таскаем.
    if (area.scrollWidth > area.clientWidth + 1) return
    const width = target.offsetWidth
    const center = target.offsetLeft + width / 2
    grip = { pointer: event.pointerId, from: event.clientX, offset: pointer(event) - center, width, center, speed: 0, time: event.timeStamp, tail: spring(center), swinging: false }
  }
  const held = () => area.dataset.held === 'true'
  /** Пункт под каплей. Его надпись темнеет: белая на белом не видна. */
  const near = (center: number) => {
    const all = items()
    return all[nearest(all.map((item) => item.offsetLeft + item.offsetWidth / 2), center)]
  }
  /** Края капли в руке: один под пальцем, другой тянется за ним, но не дальше ширины капли. */
  const stretched = ({ center, tail, width }: Grip): [number, number] => {
    const behind = center + width * Math.tanh((tail.at - center) / width)
    return [Math.min(center, behind) - width / 2, Math.max(center, behind) + width / 2]
  }
  const swing = (now: Grip) => {
    if (now.swinging || calm.matches) return
    now.swinging = true
    stop = animate((seconds) => {
      now.swinging = step(now.tail, 260, 17, seconds, 0.05)
      draw(...stretched(now), now.width)
      return now.swinging
    })
  }
  const move = (event: PointerEvent) => {
    if (!grip || event.pointerId !== grip.pointer) return
    const { width, offset } = grip
    if (!held()) {
      if (Math.abs(event.clientX - grip.from) < DRAG) return
      area.setPointerCapture(event.pointerId)
      stop()
      area.dataset.held = 'true'
    }
    // Сама капля едет точно под пальцем, пружинит только хвост.
    const [start, end] = walls()
    const center = Math.min(end - width / 2, Math.max(start + width / 2, pointer(event) - offset))
    const seconds = (event.timeStamp - grip.time) / 1000
    if (seconds > 0) {
      grip.speed += ((center - grip.center) / seconds - grip.speed) * Math.min(1, seconds / 0.03)
      grip.time = event.timeStamp
    }
    grip.center = center
    grip.tail.to = center
    if (calm.matches) grip.tail = spring(center)
    draw(...stretched(grip), width)
    swing(grip)
    const under = near(grip.center)
    for (const item of items()) item.toggleAttribute('data-under', item === under)
  }
  const up = (event: PointerEvent) => {
    if (!grip || event.pointerId !== grip.pointer) return
    const now = grip
    grip = null
    if (!held()) return
    delete area.dataset.held
    for (const item of items()) item.removeAttribute('data-under')
    stop()
    // Палец замер перед отпусканием — броска нет.
    const still = calm.matches || event.timeStamp - now.time > 60
    const speed = still ? 0 : Math.max(-FASTEST, Math.min(FASTEST, now.speed))
    const [left, right] = stretched(now)
    edges = { left: { ...spring(left), speed }, right: { ...spring(right), speed } }
    // Браузер добавит своё нажатие на пункт, с которого начали: оно лишнее.
    const swallow = (click: MouseEvent) => {
      if (!click.isTrusted) return
      click.preventDefault()
      click.stopPropagation()
    }
    addEventListener('click', swallow, true)
    setTimeout(() => removeEventListener('click', swallow, true))
    const chosen = event.type === 'pointerup' ? near(now.center + speed * THROW) : null
    if (chosen && chosen !== active()) chosen.click()
    // Раздел сменится чуть позже. Летим сразу к нему, чтобы не терять инерцию.
    settle(true, chosen ?? active())
    // Если раздел не сменился, капля вернётся.
    setTimeout(() => settle(true), 150)
  }

  area.addEventListener('pointerdown', down)
  area.addEventListener('pointermove', move)
  addEventListener('pointerup', up)
  addEventListener('pointercancel', up)
  // Первый вызов приходит сразу и не должен обрывать движение.
  let first = true
  const sizes = new ResizeObserver(() => {
    area.style.touchAction = area.scrollWidth > area.clientWidth + 1 ? '' : 'pan-y'
    if (!first) settle(false)
    first = false
  })
  sizes.observe(area)
  return {
    place: () => settle(true),
    detach: () => {
      stop()
      sizes.disconnect()
      area.removeEventListener('pointerdown', down)
      area.removeEventListener('pointermove', move)
      removeEventListener('pointerup', up)
      removeEventListener('pointercancel', up)
    },
  }
}

/** Карта смещений: у края стекло загибает картинку внутрь, как выпуклая линза, в середине не искажает. */
function lens(width: number, height: number, radius: number): string {
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  const context = canvas.getContext('2d')
  if (!context) return ''
  const image = context.createImageData(width, height)
  const bevel = Math.min(22, height / 2)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const [px, py] = [x + 0.5 - width / 2, y + 0.5 - height / 2]
      const [qx, qy] = [Math.abs(px) - width / 2 + radius, Math.abs(py) - height / 2 + radius]
      const outside = Math.hypot(Math.max(qx, 0), Math.max(qy, 0))
      const depth = radius - outside - Math.min(Math.max(qx, qy), 0)
      const power = Math.max(0, 1 - Math.max(0, depth) / bevel) ** 2
      let [nx, ny] = outside > 0 ? [Math.max(qx, 0) / outside, Math.max(qy, 0) / outside] : qx > qy ? [1, 0] : [0, 1]
      nx *= -Math.sign(px)
      ny *= -Math.sign(py)
      image.data.set([128 + nx * power * 127, 128 + ny * power * 127, 128, 255], (y * width + x) * 4)
    }
  }
  context.putImageData(image, 0, 0)
  return canvas.toDataURL()
}

// SVG-фильтр под стеклом умеет только Chromium (WebView2). В WebKitGTK остаётся обычное полупрозрачное стекло.
const refracts = /Chrome\//.test(navigator.userAgent)
const SVG = 'http://www.w3.org/2000/svg'
let lenses = 0

export function useLens<T extends HTMLElement>(ref: RefObject<T | null>): void {
  useLayoutEffect(() => {
    const element = ref.current
    if (!element || !refracts) return
    const id = `lens-${++lenses}`
    const svg = document.createElementNS(SVG, 'svg')
    svg.setAttribute('style', 'position:absolute;width:0;height:0')
    svg.setAttribute('aria-hidden', 'true')
    document.body.append(svg)
    const sizes = new ResizeObserver(() => {
      const [width, height] = [element.offsetWidth, element.offsetHeight]
      if (!width || !height) return
      const radius = Math.min(parseFloat(getComputedStyle(element).borderTopLeftRadius) || 0, width / 2, height / 2)
      svg.innerHTML = `<filter id="${id}" filterUnits="userSpaceOnUse" x="0" y="0" width="${width}" height="${height}" color-interpolation-filters="sRGB">
        <feImage href="${lens(width, height, radius)}" x="0" y="0" width="${width}" height="${height}" result="map"/>
        <feDisplacementMap in="SourceGraphic" in2="map" scale="46" xChannelSelector="R" yChannelSelector="G"/></filter>`
      element.style.setProperty('--lens', `url(#${id})`)
    })
    sizes.observe(element)
    return () => {
      sizes.disconnect()
      svg.remove()
    }
  }, [ref])
}
