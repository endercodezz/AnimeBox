import { useEffect } from 'react'
import { useLocation } from 'react-router-dom'
import { api, type Place } from './api'
import { useJobs } from './jobs'
import { placeOf } from './lib'

/** Столько без мыши и клавиатуры — и человек, скорее всего, отошёл. */
const IDLE = 5 * 60_000

let last: Place = { kind: 'home' }
let idle = false
let timer: ReturnType<typeof setTimeout> | undefined

const send = (place: Place) => void api.showPlace(place).catch(() => {})

/** Что человек делает вне плеера: это видно в Discord, если статус включён. */
export function showPlace(place: Place) {
  last = place
  if (!idle) send(place)
}

function wake() {
  clearTimeout(timer)
  timer = setTimeout(() => {
    idle = true
    send({ kind: 'idle' })
  }, IDLE)
  if (!idle) return
  idle = false
  send(last)
}

export function Presence() {
  const { pathname } = useLocation()
  const { jobs } = useJobs()
  const active = jobs.filter((job) => job.state === 'running' || job.state === 'queued').length
  const place = placeOf(pathname)
  // Про тайтл рассказывает его страница, когда узнает название, а про серию — плеер.
  useEffect(() => {
    if (place) showPlace(place === 'downloads' ? { kind: place, active } : { kind: place })
  }, [place, active])
  useEffect(() => {
    const signs = ['pointermove', 'pointerdown', 'keydown', 'wheel']
    for (const sign of signs) window.addEventListener(sign, wake, { passive: true })
    wake()
    return () => {
      clearTimeout(timer)
      for (const sign of signs) window.removeEventListener(sign, wake)
    }
  }, [])
  return null
}
