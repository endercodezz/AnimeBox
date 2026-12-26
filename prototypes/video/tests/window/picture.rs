//! Снимок экрана и то, что на нём ищем.

use std::{collections::HashMap, fs::File, path::Path};

type Color = [u8; 3];

/// Цветные полосы testsrc2 слева направо: какие каналы (R, G, B) горят.
pub const STRIPES: [[bool; 3]; 6] = [
    [true, false, false],
    [false, true, false],
    [true, true, false],
    [false, false, true],
    [true, false, true],
    [false, true, true],
];

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// По три байта на точку: R, G, B.
    pub data: Vec<u8>,
}

impl Picture {
    /// Из памяти экрана: B, G, R и лишний байт.
    pub fn from_bgrx(width: usize, height: usize, data: &[u8]) -> Self {
        let data =
            data.as_chunks().0.iter().flat_map(|[blue, green, red, _]| [*red, *green, *blue]).collect();
        Self { width, height, data }
    }

    pub fn at(&self, x: usize, y: usize) -> Color {
        let start = (y * self.width + x) * 3;
        [self.data[start], self.data[start + 1], self.data[start + 2]]
    }

    /// Часть видео без панелей.
    pub fn middle(&self) -> Self {
        let rows = 110..self.height - 110;
        let data = self.data[rows.start * self.width * 3..rows.end * self.width * 3].to_vec();
        Self { width: self.width, height: rows.len(), data }
    }

    /// Преобладающий цвет каждой полосы: движущиеся фигуры ролика не мешают.
    pub fn stripes(&self) -> [[bool; 3]; 6] {
        std::array::from_fn(|number| {
            let x = (self.width * (number * 2 + 1)) / 12;
            let mut counts = HashMap::<_, usize>::new();
            for x in [x - 30, x, x + 30] {
                for y in (120..self.height - 120).step_by(12) {
                    *counts.entry(self.at(x, y).map(|channel| channel > 128)).or_default() += 1;
                }
            }
            counts.into_iter().max_by_key(|(_, count)| *count).unwrap().0
        })
    }

    /// Панель на 60% чёрная: красная полоса под ней видна, но притушена.
    pub fn has_translucent_panel(&self) -> bool {
        let [red, green, blue] = self.at(30, self.height - 55);
        (61..170).contains(&red) && green < 60 && blue < 60
    }

    pub fn save(&self, path: &Path) {
        let mut encoder =
            png::Encoder::new(File::create(path).unwrap(), self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&self.data).unwrap();
    }
}
