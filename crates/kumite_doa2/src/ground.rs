//! A stage's ground: the height grid of its `sNN_dat.bin` (the pack's `stage_data/`, ok_doa2_converter's `grounds`).

use serde_json::Value;

/// The ground 0x305668 reads ([650784..]: cell, base, min x / z, max x / z, row length [6507A0], grid [6507A8]: u16s,
/// the low 12 bits the height in 1/1024 m); no grid: `flat` everywhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {
    flat: f32,
    cell: f32,
    base: f32,
    min: [f32; 2],
    max: [f32; 2],
    row: u32,
    grid: Vec<u8>,
}

impl Ground {
    /// From a variant of the pack's `stage_data/index.json` "ground" and the stage's data file; None when not that
    /// shape.
    pub fn new(g: &Value, data: &[u8]) -> Option<Ground> {
        let f = |v: &Value| Some(v.as_f64()? as f32);
        if let Some(flat) = g.get("flat") {
            return Some(Ground { flat: f(flat)?, ..Default::default() });
        }
        let at = usize::try_from(g["grid"].as_u64()?).ok()?;
        Some(Ground {
            flat: 0.0,
            cell: f(&g["cell"])?,
            base: f(&g["base"])?,
            min: [f(&g["min"][0])?, f(&g["min"][1])?],
            max: [f(&g["max"][0])?, f(&g["max"][1])?],
            row: u32::try_from(g["row"].as_u64()?).ok()?,
            grid: data.get(at..)?.to_vec(),
        })
    }

    /// 0x305668: the height at (`x`, `z`): the grid's four corners weighted (x the rows), + base + 1; off the grid
    /// base + 1.
    pub fn height(&self, x: f32, z: f32) -> f32 {
        if self.grid.is_empty() {
            return self.flat;
        }
        let ([x0, z0], [x1, z1], cell) = (self.min, self.max, self.cell);
        if x < x0 || x1 < x || z < z0 || z1 < z {
            return self.base + 1.0;
        }
        let (i, j) = (((x - x0) / cell) as i32, ((z - z0) / cell) as i32);
        let u = (x - (i as f32 * cell + x0)) / cell;
        let v = (z - (j as f32 * cell + z0)) / cell;
        let at = 2 * (i.wrapping_mul(self.row as i32) as u32).wrapping_add(j as u32) as usize;
        let h = |k: usize| {
            let a = at.wrapping_add(k);
            f32::from(u16::from_le_bytes([self.grid.get(a).copied().unwrap_or(0), self.grid.get(a.wrapping_add(1)).copied().unwrap_or(0)]) & 0xFFF)
        };
        let r = 2 * self.row as usize;
        let (iu, iv) = (1.0 - u, 1.0 - v);
        (iu * iv * h(0) + iu * v * h(2) + u * iv * h(r) + u * v * h(r + 2)) * f32::from_bits(0x3A80_0000) + self.base + 1.0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_ground_weighs_its_grid_and_is_flat_off_it() {
        // a 2 x 2 grid: heights 0, 1024, 2048, 0 (bit 15 set: not height)
        let data = [0u16, 1024, 2048, 0x8000].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let g = Ground::new(&serde_json::json!({"cell": 1.0, "base": 0.5, "min": [0.0, 0.0], "max": [1.0, 1.0], "row": 2, "grid": 0}), &data).unwrap();
        assert_eq!(g.height(0.0, 0.0), 1.5);
        assert_eq!(g.height(0.0, 0.5), 2.0);
        assert_eq!(g.height(0.5, 0.5), 2.25);
        assert_eq!(g.height(-1.0, 0.0), 1.5);
        // past the grid's bytes reads 0
        assert_eq!(g.height(1.0, 1.0), 1.5);
        let flat = Ground::new(&serde_json::json!({"flat": 1.95}), &[]).unwrap();
        assert_eq!(flat.height(3.0, 4.0), 1.95_f32);
        assert!(Ground::new(&serde_json::json!({"cell": 1.0}), &data).is_none());
    }
}
