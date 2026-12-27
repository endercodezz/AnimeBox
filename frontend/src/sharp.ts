/** Уменьшение постеров. Браузер ужимает картинку за один проход и теряет точки: на тонких линиях появляется лесенка. */

/** Во сколько раз размер первого шага больше нужного: дальше картинка уменьшается ровно вдвое за шаг. */
export function firstStep(ratio: number): number {
  return ratio <= 1 ? 1 : 2 ** Math.ceil(Math.log2(ratio))
}

/** Рисует картинку во весь холст, как `object-fit: cover`. Точек в холсте ровно столько, сколько на экране. */
export function drawSharp(image: HTMLImageElement, canvas: HTMLCanvasElement) {
  const width = Math.round(canvas.clientWidth * devicePixelRatio)
  const height = Math.round(canvas.clientHeight * devicePixelRatio)
  if (!width || !height || (canvas.width === width && canvas.height === height && canvas.dataset.drawn)) return
  const ratio = Math.min(image.naturalWidth / width, image.naturalHeight / height)
  const cut = { width: width * ratio, height: height * ratio }
  let step = firstStep(ratio)
  let from: CanvasImageSource = image
  let area = { x: (image.naturalWidth - cut.width) / 2, y: (image.naturalHeight - cut.height) / 2, ...cut }
  for (;;) {
    const to = step === 1 ? canvas : document.createElement('canvas')
    to.width = width * step
    to.height = height * step
    const context = to.getContext('2d')
    if (!context) return
    context.imageSmoothingQuality = 'high'
    context.drawImage(from, area.x, area.y, area.width, area.height, 0, 0, to.width, to.height)
    if (step === 1) break
    from = to
    area = { x: 0, y: 0, width: to.width, height: to.height }
    step /= 2
  }
  canvas.dataset.drawn = 'true'
}
