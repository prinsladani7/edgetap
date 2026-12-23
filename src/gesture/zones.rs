use crate::config::{Edge, ZonesSection};
use crate::events::Corner;

/// Classification of a normalized `(x, y)` coordinate in `0.0..=1.0`.
/// Corners always take priority over edge strips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Zone {
    Corner(Corner),
    Edge(Edge),
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZoneMap {
    pub right_edge_ratio: f32,
    pub bottom_edge_ratio: f32,
    pub left_edge_ratio: f32,
    pub top_edge_ratio: f32,
    pub corner_width_ratio: f32,
    pub corner_height_ratio: f32,
}

impl From<&ZonesSection> for ZoneMap {
    fn from(z: &ZonesSection) -> Self {
        Self {
            right_edge_ratio: z.right_edge_ratio,
            bottom_edge_ratio: z.bottom_edge_ratio,
            left_edge_ratio: z.left_edge_ratio,
            top_edge_ratio: z.top_edge_ratio,
            corner_width_ratio: z.corner_width_ratio,
            corner_height_ratio: z.corner_height_ratio,
        }
    }
}

impl ZoneMap {
    /// Classify a normalized coordinate `x, y ∈ [0.0, 1.0]`.
    /// Corners are evaluated first so they strictly take precedence over edge strips.
    pub fn classify(&self, x: f32, y: f32) -> Zone {
        let cw = self.corner_width_ratio;
        let ch = self.corner_height_ratio;

        if x <= cw && y <= ch {
            return Zone::Corner(Corner::TopLeft);
        }
        if x >= 1.0 - cw && y <= ch {
            return Zone::Corner(Corner::TopRight);
        }
        if x <= cw && y >= 1.0 - ch {
            return Zone::Corner(Corner::BottomLeft);
        }
        if x >= 1.0 - cw && y >= 1.0 - ch {
            return Zone::Corner(Corner::BottomRight);
        }

        if x >= 1.0 - self.right_edge_ratio {
            return Zone::Edge(Edge::Right);
        }
        if y >= 1.0 - self.bottom_edge_ratio {
            return Zone::Edge(Edge::Bottom);
        }
        if x <= self.left_edge_ratio {
            return Zone::Edge(Edge::Left);
        }
        if y <= self.top_edge_ratio {
            return Zone::Edge(Edge::Top);
        }

        Zone::Center
    }

    /// Classify a display-space cursor coordinate for the explicit `ScreenEdgeFallback` mode.
    /// Corners are intentionally excluded so clicking window close/Start controls never triggers gestures.
    pub fn classify_screen_edge(
        &self,
        x: f32,
        y: f32,
        screen_width: f32,
        screen_height: f32,
    ) -> Zone {
        if !screen_width.is_finite()
            || !screen_height.is_finite()
            || screen_width <= 0.0
            || screen_height <= 0.0
        {
            return Zone::Center;
        }
        let nx = x / screen_width;
        let ny = y / screen_height;
        if !(0.0..=1.0).contains(&nx) || !(0.0..=1.0).contains(&ny) {
            return Zone::Center;
        }

        // Narrow screen-edge strip (max 24 px or configured ratio capped tightly) so normal desktop
        // work near the sides of a monitor is minimally disrupted.
        let right_px = (screen_width * (self.right_edge_ratio * 0.15)).clamp(8.0, 28.0);
        let bottom_px = (screen_height * (self.bottom_edge_ratio * 0.15)).clamp(8.0, 28.0);
        let left_px = (screen_width * (self.left_edge_ratio * 0.15)).clamp(8.0, 28.0);
        let top_px = (screen_height * (self.top_edge_ratio * 0.15)).clamp(8.0, 28.0);
        let corner_guard_px = 64.0;

        if y < corner_guard_px || y > screen_height - corner_guard_px {
            // Keep screen corners strictly safe for OS controls (Start, Close, Show Desktop).
            if x < corner_guard_px || x > screen_width - corner_guard_px {
                return Zone::Center;
            }
        }

        if x >= screen_width - right_px {
            Zone::Edge(Edge::Right)
        } else if y >= screen_height - bottom_px {
            Zone::Edge(Edge::Bottom)
        } else if x <= left_px {
            Zone::Edge(Edge::Left)
        } else if y <= top_px {
            Zone::Edge(Edge::Top)
        } else {
            Zone::Center
        }
    }
}
