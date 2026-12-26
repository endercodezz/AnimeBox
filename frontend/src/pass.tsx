import { useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { onPass, type PassEvent } from './api'
import { sentence } from './lib'
import { useRoom } from './room'
import { Icon, useToast } from './ui'

/** Файл `.animebox` можно бросить в любое место окна: откроется раздел «Вместе», останется ввести пароль. */
export function PassDrop() {
  const [over, setOver] = useState(false)
  const { room } = useRoom()
  const navigate = useNavigate()
  const toast = useToast()
  const handle = useRef<(event: PassEvent) => void>(() => {})
  useEffect(() => {
    handle.current = (event) => {
      setOver(event.kind === 'over')
      if (event.kind === 'wrong') toast(sentence(event.reason))
      if (event.kind !== 'file') return
      if (room) toast('Сначала выйдите из лобби, потом меняйте сервер')
      else navigate('/together', { state: { file: event.text } })
    }
  })
  useEffect(() => onPass((event) => handle.current(event)), [])
  if (!over) return null
  return (
    <div className="pass-drop">
      <Icon name="file" size={56} />
      <h1>Отпустите файл</h1>
    </div>
  )
}
