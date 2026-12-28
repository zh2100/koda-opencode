//! Koda's pin version of the mark in `packages/app/src/pages/new-session/new-session-view.tsx`.
//! Both the moving flat letters and the playable pins come from this same grid. Three stage
//! units per cell, with the original 78 columns so the paddle and game bounds stay unchanged.

pub const COLS: usize = 78;
pub const ROWS: usize = 20;
pub const CELL: f64 = 3.0;
pub const WIDTH: f64 = COLS as f64 * CELL;
pub const HEIGHT: f64 = ROWS as f64 * CELL;
pub const SLOT: [f64; 2] = [75.0, 9.0];
pub const COUNTER: [f64; 2] = [72.0 * CELL, 12.5 * CELL];
pub const BASELINE: f64 = 18.0 * CELL;

// Exclusive right edges of the icon, K, o, d, a. The gaps between them belong to no pin.
const ENDS: [usize; 5] = [20, 39, 51, 64, COLS];
pub const PARTS: usize = ENDS.len();
pub const LAST: usize = PARTS - 1;
pub const CENTRES: [f64; PARTS] = [30.0, 96.0, 135.0, 174.0, 216.0];

// A–H sample the ribbon colours of koda-brand-icon.png. The letters use the theme's
// foreground (3), with recessed pins (1) in the lower half of each counter.
pub const RIBBON: [[f64; 3]; 8] = [
    [0., 237., 248.], [0., 186., 252.], [39., 112., 252.], [16., 13., 161.],
    [86., 34., 231.], [176., 0., 250.], [234., 50., 255.], [103., 107., 252.],
];
pub const FIRST_RIBBON: usize = 5;
const GRID: [&[u8; COLS]; ROWS] = [
    b".....A........................................................................",
    b"...AAA.......AAAAAAA..........................................................",
    b".AAAAA......AAAAAAA...........................................................",
    b"AAAABB....AAAAAAAA.......3333.....33333......................333..............",
    b"AAABBB...AAAAAAAA........3333....33333.......................333..............",
    b"AABBBC..ABBBBBBA.........3333...33333........................333..............",
    b"ABBBCC.BBBBBBB...........3333..33333.........................333..............",
    b"ABBCCABBBBBBB............3333.33333.......333333.......33333.333.....33333.333",
    b"BBCCABBBCCCC.............333333333.......33333333.....3333333333....3333333333",
    b"BCCABBCCCCC..............33333333.......3333333333...33333333333...33333333333",
    b"BCABCCCCCCDD.............33333333......3333....3333.3333....3333..3333....3333",
    b"CABCCCHHDDEEE............333333333.....333......333.333......333..333......333",
    b"ABCCHHHDDEEEEE...........3333.33333....333......333.333......333..333......333",
    b"ABCHHH.DEEEEEEF..........3333..33333...333111111333.333111111333..333111111333",
    b"BCHHDD..EEEEEFFF.........3333...33333..333311113333.333311113333..333311113333",
    b"BHHDDD...EEEEFFFF........3333....33333..3333333333...33333333333...33333333333",
    b"BDDEEE....FFFFFFFG.......3333.....33333..33333333.....3333333333....3333333333",
    b"AEEEEE......FFFGGGG......3333......3333...333333.......33333.333.....33333.333",
    b"..CCCC.......GGGGGGG..........................................................",
    b"....CC........................................................................",
];

pub struct Run {
    pub part: usize,
    pub row: u8,
    pub columns: std::ops::Range<u8>,
    pub level: u8,
}

impl Run {
    pub fn rect(&self) -> [f64; 4] {
        [f64::from(self.columns.start) * CELL, f64::from(self.row) * CELL, self.columns.len() as f64 * CELL, CELL]
    }
}

/// Merge adjacent cells once so the flat wordmark and shimmer need only one quad per run.
pub static RUNS: std::sync::LazyLock<Vec<Run>> = std::sync::LazyLock::new(|| {
    let mut runs = Vec::new();
    for (row, cells) in GRID.iter().enumerate() {
        let mut start = 0;
        for (part, end) in ENDS.into_iter().enumerate() {
            for group in cells[start..end].chunk_by(|a, b| a == b) {
                let columns = start as u8..(start + group.len()) as u8;
                start += group.len();
                let level = match group[0] {
                    b'.' => continue,
                    b'A'..=b'H' => FIRST_RIBBON as u8 + group[0] - b'A',
                    n => n - b'0',
                };
                runs.push(Run { part, row: row as u8, columns, level });
            }
        }
    }
    runs
});
