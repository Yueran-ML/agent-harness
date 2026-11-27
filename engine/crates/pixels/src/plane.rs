//! A plane of samples in memory, and a rectangle of samples: what the server, the retouching and
//! the warping crates share (photo spec §5.8).

/// A plane of samples in memory: `width × height` of them, row after row.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane<T> {
    pub width: u32,
    pub height: u32,
    pub data: Vec<T>,
}

impl<T: Copy> Plane<T> {
    /// The plane of `width × height` samples, each `fill`.
    #[must_use]
    pub fn new(width: u32, height: u32, fill: T) -> Plane<T> {
        Plane {
            width,
            height,
            data: vec![fill; width as usize * height as usize],
        }
    }

    /// Where the sample `(x, y)` is in `data`.
    fn index(&self, x: u32, y: u32) -> usize {
        y as usize * self.width as usize + x as usize
    }

    /// The sample at `(x, y)`.
    ///
    /// # Panics
    /// `(x, y)` is outside the plane.
    #[must_use]
    pub fn at(&self, x: u32, y: u32) -> T {
        assert!(
            x < self.width && y < self.height,
            "({x}, {y}) is outside a plane of {} × {}",
            self.width,
            self.height
        );
        self.data[self.index(x, y)]
    }

    /// The sample at `(x, y)`, to be changed.
    ///
    /// # Panics
    /// `(x, y)` is outside the plane.
    pub fn at_mut(&mut self, x: u32, y: u32) -> &mut T {
        assert!(
            x < self.width && y < self.height,
            "({x}, {y}) is outside a plane of {} × {}",
            self.width,
            self.height
        );
        let at = self.index(x, y);
        &mut self.data[at]
    }

    /// The sample at `(x, y)`; none outside the plane.
    #[must_use]
    pub fn get(&self, x: i64, y: i64) -> Option<T> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        (x < self.width && y < self.height).then(|| self.data[self.index(x, y)])
    }

    /// The sample at `(x, y)`, or outside the plane the sample of its edge nearest to it.
    ///
    /// # Panics
    /// The plane has no samples.
    #[must_use]
    pub fn clamped(&self, x: i64, y: i64) -> T {
        assert!(
            self.width > 0 && self.height > 0,
            "a plane of no samples has no edge"
        );
        let x = held(x, self.width);
        let y = held(y, self.height);
        self.data[self.index(x, y)]
    }
}

/// `at` held to `0..side` (`side` at least 1).
fn held(at: i64, side: u32) -> u32 {
    let last = i64::from(side) - 1;
    u32::try_from(at.clamp(0, last)).unwrap_or(0)
}

/// A rectangle of samples, from `(x0, y0)` to `(x1, y1)`, exclusive at the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
}

impl Rect {
    /// The rectangle from `(x0, y0)` to `(x1, y1)`, exclusive at the end.
    #[must_use]
    pub const fn new(x0: i64, y0: i64, x1: i64, y1: i64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    /// The rectangle of `width × height` samples from `(0, 0)`.
    #[must_use]
    pub fn of_size(width: u32, height: u32) -> Rect {
        Rect {
            x0: 0,
            y0: 0,
            x1: i64::from(width),
            y1: i64::from(height),
        }
    }

    /// Whether it holds no sample.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    /// What it has in common with `other` (empty where nothing).
    #[must_use]
    pub fn intersection(self, other: Rect) -> Rect {
        Rect {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        }
    }

    /// Whether it holds the sample `(x, y)`.
    #[must_use]
    pub fn contains(self, x: i64, y: i64) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }

    /// How many samples across and down it holds; none where its end is before its start, or
    /// where it is wider or higher than a plane can be.
    #[must_use]
    pub fn size(self) -> Option<(u32, u32)> {
        let width = u32::try_from(self.x1.checked_sub(self.x0)?).ok()?;
        let height = u32::try_from(self.y1.checked_sub(self.y0)?).ok()?;
        Some((width, height))
    }
}
