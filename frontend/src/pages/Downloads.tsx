import { Link } from 'react-router-dom'
import { api, message, type Job } from '../api'
import { useJobs } from '../jobs'
import { episodes, size } from '../lib'
import { savedLink, titleLink } from '../links'
import { Bar, Button, Empty, IconButton, Poster, Top, useToast } from '../ui'

const order = { running: 0, queued: 1, paused: 2, failed: 3, done: 4 }

const rate = (speed: number) => `${(speed / 1e6).toFixed(1).replace('.', ',')} МБ/с`

function status(job: Job): string {
  if (job.state === 'failed') return job.error ?? 'Не удалось скачать'
  if (job.state === 'queued') return 'Ждёт очереди'
  if (job.state === 'paused') return 'На паузе'
  if (job.state === 'done') return job.error ? `Скачана, но ${job.error}` : 'Скачана'
  if (job.compressing) return job.progress === null ? 'Скачана, ждёт сжатия' : `Скачана, сжимаем: ${Math.round(job.progress * 100)} %`
  if (!job.bytes) return 'Ищем видео'
  const share = job.progress === null ? '' : `${Math.round(job.progress * 100)} %, `
  return `${share}${size(job.bytes)}${job.speed ? `, ${rate(job.speed)}` : ''}`
}

export function DownloadsPage() {
  const { jobs, reload } = useJobs()
  const toast = useToast()
  const run = (...actions: Promise<unknown>[]) => Promise.all(actions).then(reload, (error) => toast(message(error)))
  const sorted = jobs.toSorted((a, b) => order[a.state] - order[b.state] || a.id - b.id)
  // Серии одного аниме держим вместе, первым идёт то, что качается сейчас.
  const groups = [...new Set(sorted.map((job) => job.title_id))].map((id) => ({ id, list: sorted.filter((job) => job.title_id === id) }))
  const done = jobs.filter((job) => job.state === 'done')
  const going = jobs.filter((job) => job.state === 'running' || job.state === 'queued')
  const paused = jobs.filter((job) => job.state === 'paused')
  const speed = going.reduce((sum, job) => sum + (job.compressing ? 0 : job.speed), 0)

  if (!jobs.length)
    return (
      <Empty title="Загрузок нет">
        <p>Откройте тайтл, нажмите «Скачать» и отметьте серии.</p>
      </Empty>
    )
  return (
    <>
      <Top title="Загрузки" note={[going.length ? `Осталось: ${episodes(going.length)}` : 'Сейчас ничего не качается', speed > 0 && rate(speed)].filter(Boolean).join(', ')}>
          {going.length > 0 ? (
            <Button icon="pause" onClick={() => run(...going.map((job) => api.pauseJob(job.id)))}>
              Остановить все
            </Button>
          ) : (
            paused.length > 0 && (
              <Button icon="play" onClick={() => run(...paused.map((job) => api.resumeJob(job.id)))}>
                Продолжить все
              </Button>
            )
          )}
          {done.length > 0 && <Button onClick={() => run(...done.map((job) => api.removeJob(job.id)))}>Убрать готовые</Button>}
      </Top>
      <div className="batches">
      {groups.map(({ id, list }) => (
        <section key={id} className="panel batch">
          <Poster src={list[0].poster} title={list[0].title} />
          <div>
            <h2>
              <Link to={list.every((job) => job.state === 'done') ? savedLink(id) : titleLink(id)}>{list[0].title}</Link>
            </h2>
            {list.map((job) => (
              <div key={job.id} className="list-item">
                <b className="number">{job.number}</b>
                <div className="grow">
                  <span className={job.state === 'failed' ? 'danger first-up' : ''}>{status(job)}</span>
                  {job.state === 'running' && <Bar value={job.progress ?? 0} />}
                </div>
                {(job.state === 'running' || job.state === 'queued') && (
                  <IconButton icon="pause" label="Пауза" onClick={() => run(api.pauseJob(job.id))} />
                )}
                {job.state === 'paused' && <IconButton icon="play" label="Продолжить" onClick={() => run(api.resumeJob(job.id))} />}
                {job.state === 'failed' && <IconButton icon="retry" label="Повторить" onClick={() => run(api.resumeJob(job.id))} />}
                <IconButton icon="close" label={job.state === 'done' ? 'Убрать из списка' : 'Отменить'} onClick={() => run(api.removeJob(job.id))} />
              </div>
            ))}
          </div>
        </section>
      ))}
      </div>
    </>
  )
}
