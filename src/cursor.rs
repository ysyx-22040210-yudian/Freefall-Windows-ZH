use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::protocol::Screen;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cursor {
    pub x: u32,
    pub y: u32,
}

impl Cursor {
    pub fn center(screen: Screen) -> Self {
        Self {
            x: screen.width / 2,
            y: screen.height / 2,
        }
    }

    pub fn target(self, cmd: &Value, screen: Screen) -> Result<Self> {
        self.resolve(cmd, screen, false)
    }

    pub fn resolve(self, cmd: &Value, screen: Screen, strict: bool) -> Result<Self> {
        let axis = |value: Option<&Value>, start: u32, extent: u32| -> Result<u32> {
            let Some(value) = value else { return Ok(start) };
            let n = if let Some(delta) = value["relative"].as_f64() {
                start as f64 + delta
            } else {
                value["absolute"]
                    .as_f64()
                    .or_else(|| value.as_f64())
                    .context("Invalid cursor coordinate")?
            };
            ensure!(extent > 0, "Empty screen");
            if strict {
                ensure!(
                    (0.0..f64::from(extent)).contains(&n.round()),
                    "Cursor outside selected display"
                );
            }
            Ok(n.round().clamp(0.0, (extent - 1) as f64) as u32)
        };
        Ok(Self {
            x: axis(cmd.get("x"), self.x, screen.width)?,
            y: axis(cmd.get("y"), self.y, screen.height)?,
        })
    }

    pub fn scale(self, screen: Screen, dimensions: (u32, u32)) -> (i32, i32) {
        fn axis(n: u32, from: u32, to: u32) -> i32 {
            ((n as f64 * to as f64 / from as f64).round() as u32).min(to.saturating_sub(1)) as i32
        }
        (
            axis(self.x, screen.width, dimensions.0),
            axis(self.y, screen.height, dimensions.1),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn motion_clamps_before_and_after_scaling() -> Result<()> {
        let screen = Screen {
            width: 1280,
            height: 720,
            ink: true,
        };
        let cursor = Cursor::center(screen)
            .target(&json!({"x":{"absolute":-20},"y":{"relative":1200}}), screen)?;
        assert_eq!(cursor, Cursor { x: 0, y: 719 });
        assert_eq!(cursor.scale(screen, (640, 360)), (0, 359));
        assert!(cursor.target(&json!({"x":{"bogus":12}}), screen).is_err());
        Ok(())
    }
}
