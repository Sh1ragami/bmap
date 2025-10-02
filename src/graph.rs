use git2::Oid;
use ratatui::style::{Color, Style};
use ratatui::text::Span;

use crate::gitdata::Node;

// Very simple lane assignment similar to git log --graph idea.
// Maintains a vector of lanes, each lane optionally expecting a particular Oid next.
pub fn assign_lanes(nodes: &mut [Node]) -> usize {
    let mut lanes: Vec<Option<Oid>> = Vec::new();
    let mut max_lanes = 1usize;

    for node in nodes {
        let oid = node.oid;
        // Find if this oid is expected on an existing lane
        let mut lane_idx = None;
        for (i, slot) in lanes.iter().enumerate() {
            if slot.is_some() && slot.unwrap() == oid {
                lane_idx = Some(i);
                break;
            }
        }
        // Else first free lane
        if lane_idx.is_none() {
            // find first None slot
            if let Some(i) = lanes.iter().position(|s| s.is_none()) {
                lane_idx = Some(i);
            } else {
                lanes.push(None);
                lane_idx = Some(lanes.len() - 1);
            }
        }
        let lane = lane_idx.unwrap();
        node.lane = lane;

        // Clear consumed expectation
        if lanes[lane].is_some() && lanes[lane].unwrap() == oid {
            lanes[lane] = None;
        }

        // Set expectations for parents: first parent continues same lane, others spawn new lanes
        if let Some((first, rest)) = node.parents.split_first() {
            lanes[lane] = Some(*first);
            for p in rest {
                if let Some(i) = lanes.iter().position(|s| s.is_none()) {
                    lanes[i] = Some(*p);
                } else {
                    lanes.push(Some(*p));
                }
            }
        }
        max_lanes = max_lanes.max(lanes.len());
    }
    max_lanes
}

// Precompute a simple ASCII graph column for each node.
// We do not draw merges/edges perfectly yet; we show '*' at node.lane and '|' for active lanes.
pub fn lane_color(idx: usize) -> Color {
    match idx % 6 {
        0 => Color::LightCyan,
        1 => Color::Magenta,
        2 => Color::Yellow,
        3 => Color::Green,
        4 => Color::LightBlue,
        _ => Color::LightRed,
    }
}

pub fn graph_spans(lane: usize, lanes: usize) -> Vec<Span<'static>> {
    // Use Unicode bullets and pipes; color by lane.
    let mut v = Vec::with_capacity(lanes * 2);
    for i in 0..lanes {
        if i == lane {
            v.push(Span::styled("●", Style::default().fg(lane_color(i))));
        } else {
            v.push(Span::styled("│", Style::default().fg(Color::DarkGray)));
        }
        v.push(Span::raw(" "));
    }
    v
}
