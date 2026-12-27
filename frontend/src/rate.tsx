import { useState, type CSSProperties } from 'react'
import { api, message } from './api'
import { Button, Dialog, useToast } from './ui'

type Rated = { id: string; title: string; score: number | null; list: unknown }

/** Окно оценки: одно и то же в списках и на странице аниме. */
export function Rate({ item, close, saved }: { item: Rated; close: () => void; saved: () => void }) {
  const [score, setScore] = useState(item.score ?? 50)
  const toast = useToast()
  const save = (value: number | null) =>
    api.setScore(item.id, value).then(
      () => {
        saved()
        close()
      },
      (error) => toast(message(error)),
    )
  return (
    <Dialog
      small
      title="Ваша оценка"
      close={close}
      actions={
        <>
          <Button main onClick={() => save(score)}>
            Сохранить
          </Button>
          {item.score !== null && <Button onClick={() => save(null)}>Убрать</Button>}
        </>
      }
    >
      <p className="muted">{item.title}</p>
      <output className="rate-score">{score}</output>
      <input
        className="rate"
        type="range"
        min={0}
        max={100}
        value={score}
        aria-label="Оценка от 0 до 100"
        style={{ '--played': `${score}%` } as CSSProperties}
        onChange={(event) => setScore(Number(event.target.value))}
        onKeyDown={(event) => event.key === 'Enter' && void save(score)}
      />
      {!item.list && <p className="muted">Аниме появится в «Моих списках».</p>}
    </Dialog>
  )
}
