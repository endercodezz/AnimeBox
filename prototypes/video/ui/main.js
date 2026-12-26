const { invoke } = window.__TAURI__.core
const { listen } = window.__TAURI__.event
const el = (id) => document.getElementById(id)
const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`
const state = { time: 0, duration: 0 }
const call = (name, args) => invoke(name, args).catch((error) => { el('info').textContent = error })

const showTime = () => { el('time').textContent = `${clock(state.time)} / ${clock(state.duration)}` }
const showPause = (paused) => { el('toggle').textContent = paused ? 'Продолжить' : 'Пауза' }

const listening = listen('player', ({ payload }) => {
  if (payload.kind === 'time' || payload.kind === 'duration') {
    state[payload.kind] = payload.value
    showTime()
  }
  if (payload.kind === 'pause') showPause(payload.value)
  if (payload.kind === 'loaded') el('info').textContent = `${payload.video}, ${payload.hwdec || 'без hwdec'}, ${payload.vo}`
  if (payload.kind === 'error') el('info').textContent = payload.message
})

// Первые события могли прийти до загрузки страницы.
listening.then(() => invoke('snapshot')).then(({ time, duration, pause }) => {
  Object.assign(state, { time, duration })
  showTime()
  showPause(pause)
})

el('open').addEventListener('submit', (event) => {
  event.preventDefault()
  call('open', { target: el('target').value, referrer: el('referrer').value })
})
el('toggle').addEventListener('click', () => call('toggle_pause'))
el('back').addEventListener('click', () => call('seek', { seconds: -10 }))
el('forward').addEventListener('click', () => call('seek', { seconds: 10 }))
