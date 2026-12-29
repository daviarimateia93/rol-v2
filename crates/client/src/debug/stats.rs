//! Frame statistics shown on screen with the debug text.
//!
//! - **Frame time**: from the start of one frame to the start of the next, as the
//!   player feels it (includes waiting for vsync). Shown as the average and the
//!   worst of the last second: the average says how fast, the worst says whether
//!   it stutters.
//! - **CPU time**: how long our code took to prepare and submit the frame.
//! - **GPU time**: how long the GPU took to run the main pass (see `render::gpu_timer`).
//! - **Draw calls and triangles**: how much work was sent to the GPU.
//! - **Ground**: the point of the ground under the mouse (milestone 5), or "none".
//! - **Cells** (milestone 7): the terrain cells loaded and loading, their GPU memory against
//!   the budget, the cell the character is in, and the GPU memory of the other assets
//!   (logical bytes uploaded), the horizon map's on its own (milestone 8).
//! - **Levels of detail** (milestone 8): the terrain's nodes drawn at each level, 0 the
//!   finest, and whether `L` tints them.
//! - **Shadows** (milestone 12): the shadow passes' GPU time (part of the frame's, which counts
//!   them too) on the frame's line, and the shadow maps' memory after the mipmaps and the ground.
//!   With `K` (the receivers tinted by cascade, the shadows' debug view) that line shows instead
//!   the triangles each cascade's pass drew, the terrain's and the meshes' (`terrain+meshes`, in
//!   thousands), and their draws. The overlay keeps its height and width (the acceptance tests
//!   read the scene below and beside it).

use std::collections::VecDeque;
use std::fmt::Write;
use std::time::Duration;

use glam::Vec3;

/// How far back the average and the worst frame time look.
pub const WINDOW: Duration = Duration::from_secs(1);

/// The frame times of the last [`WINDOW`].
pub struct FrameTimes {
    times: VecDeque<Duration>,
    total: Duration,
}

impl Default for FrameTimes {
    fn default() -> Self {
        Self {
            // a second at 240 fps, so a fast display does not grow it either
            times: VecDeque::with_capacity(256),
            total: Duration::ZERO,
        }
    }
}

impl FrameTimes {
    pub fn record(&mut self, frame_time: Duration) {
        self.times.push_back(frame_time);
        self.total += frame_time;
        // drop the oldest frames while the rest still cover the whole window
        while let Some(&oldest) = self.times.front() {
            if self.total - oldest < WINDOW {
                break;
            }
            self.total -= oldest;
            self.times.pop_front();
        }
    }

    pub fn average(&self) -> Duration {
        match self.times.len() {
            0 => Duration::ZERO,
            count => self.total / count as u32,
        }
    }

    pub fn worst(&self) -> Duration {
        self.times.iter().copied().max().unwrap_or_default()
    }
}

/// The streaming of the terrain's cells and the GPU memory, as the overlay shows them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CellStats {
    pub loaded: usize,
    pub loading: usize,
    /// The loaded cells' GPU bytes, and their budget.
    pub cell_bytes: u64,
    pub budget: u64,
    /// The cell the character is in.
    pub character_cell: Option<(i32, i32)>,
    /// GPU bytes of textures, terrain layers, meshes and the horizon map.
    pub textures: u64,
    pub layers: u64,
    /// Of the textures' and layers' bytes, those block-compressed (BC7, milestone 10).
    pub compressed: u64,
    pub meshes: u64,
    pub horizon: u64,
    /// Whether the cells are outlined (`C`).
    pub outlined: bool,
    /// The terrain's nodes drawn at each level of detail, the first `lod_levels` of them.
    pub lod_nodes: [usize; 8],
    pub lod_levels: usize,
    /// Whether the terrain is tinted by level of detail (`L`).
    pub lod_tinted: bool,
}

/// The props a frame drew (milestone 9): how many at each level of detail, how many the
/// culling left out, and their kinds' assets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PropOverlay {
    pub per_level: [u32; 8],
    pub culled: u32,
    /// The kinds registered, of the region's table.
    pub kinds_ready: usize,
    pub kinds: usize,
    /// The registered kinds' GPU bytes.
    pub bytes: u64,
}

/// The far props a frame drew (milestone 10): how many, from how many cells, how many the
/// culling left out, and their records' memory; since milestone 11 the impostors drawn (the
/// near path's ones too) and their atlases' memory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FarOverlay {
    pub drawn: u32,
    pub cells: u32,
    pub culled: u32,
    pub bytes: u64,
    pub impostors: u32,
    pub impostor_bytes: u64,
}

/// The shadows a frame drew (milestone 12): their maps' memory and each cascade's casters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShadowOverlay {
    pub bytes: u64,
    /// Each cascade's triangles, the terrain's and the meshes', the first `cascades` of them.
    pub triangles: [(u32, u32); 4],
    /// Each cascade's draws.
    pub cascade_draws: [u32; 4],
    pub cascades: usize,
    /// The shadow passes' draw calls.
    pub draws: u32,
    /// Whether `K` tints the receivers by cascade.
    pub tinted: bool,
}

/// The connection's line of the overlay (milestone 13), when the client is online.
#[derive(Debug, Clone, PartialEq)]
pub struct NetworkOverlay {
    /// The server's address.
    pub server: std::sync::Arc<str>,
    /// Why the connection was lost, if it was.
    pub lost: Option<std::sync::Arc<str>>,
    /// The client's estimate of the server's tick (milestone 14, D3).
    pub tick: u64,
    /// Players in view, the own one included.
    pub players: usize,
    pub bytes_in_per_second: f64,
    pub bytes_out_per_second: f64,
    /// The lowest round trip measured lately, once a pong has arrived.
    pub round_trip: Option<Duration>,
    /// How far ahead of the server the own character is predicted, in ticks.
    pub lead: f64,
    /// How far behind the server the others are drawn, in ticks.
    pub mirror_delay: f64,
    /// Corrections of the own character's prediction so far (milestone 14, D4).
    pub corrections: u64,
}

/// Everything the overlay shows about one frame.
#[derive(Debug, Clone, Default)]
pub struct FrameReport {
    pub average: Duration,
    pub worst: Duration,
    pub cpu: Duration,
    /// `None` when the GPU cannot time passes (no `TIMESTAMP_QUERY`) or no
    /// measurement has arrived yet. The frame's passes, the shadow passes included.
    pub gpu: Option<Duration>,
    /// The shadow passes' part of it (milestone 12), when there were any.
    pub gpu_shadows: Option<Duration>,
    pub draw_calls: u32,
    pub triangles: u32,
    /// Whether textures are sampled with mipmaps (a debug toggle).
    pub mipmaps: bool,
    /// Where the ray through the mouse cursor meets the ground; `None` when it points
    /// at the sky or there is no cursor (captures).
    pub ground: Option<Vec3>,
    /// Where the simulation has the character and at which tick.
    pub character: Option<(Vec3, u64)>,
    /// Whether the ground too steep to walk on is outlined (a debug toggle).
    pub unwalkable: bool,
    /// The terrain cells and the GPU memory, once there is a region.
    pub cells: Option<CellStats>,
    /// The props, once there is a region (milestone 9).
    pub props: Option<PropOverlay>,
    /// The far props (milestone 10).
    pub far: Option<FarOverlay>,
    /// The shadows (milestone 12): `None` when they are off.
    pub shadows: Option<ShadowOverlay>,
    /// The connection (milestone 13): `None` offline.
    pub network: Option<NetworkOverlay>,
    /// A fixed-step capture: the CPU and GPU times are left out, because they
    /// change from run to run and a capture of frame N must always be the same.
    pub reproducible: bool,
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}

/// Writes the overlay text into `out` (cleared first and reused between frames).
/// `context` is a line from the caller about what is on screen (the debug tools
/// know nothing about the scene).
pub fn write_overlay(out: &mut String, report: &FrameReport, context: &str) {
    out.clear();
    let fps = if report.average.is_zero() {
        0.0
    } else {
        1.0 / report.average.as_secs_f64()
    };
    // writing into a String cannot fail; the frame's, the CPU's and the GPU's times share a
    // line (milestone 10: the far props' line takes the other, so the overlay keeps the
    // height the acceptance tests read the scene below)
    let _ = write!(
        out,
        "frame {:.2} ms avg, {:.2} worst ({fps:.0} fps); ",
        milliseconds(report.average),
        milliseconds(report.worst),
    );
    let _ = if report.reproducible {
        writeln!(out, "cpu, gpu not in captures")
    } else {
        write!(out, "cpu {:.2} ms, gpu ", milliseconds(report.cpu)).and_then(|()| {
            match (report.gpu, report.gpu_shadows) {
                (Some(gpu), Some(shadows)) => writeln!(
                    out,
                    "{:.2} ms, shadows {:.2}",
                    milliseconds(gpu),
                    milliseconds(shadows)
                ),
                (Some(gpu), None) => writeln!(out, "{:.2} ms", milliseconds(gpu)),
                (None, _) => writeln!(out, "n/a"),
            }
        })
    };
    let _ = write!(
        out,
        "{} draw calls, {} triangles",
        report.draw_calls, report.triangles
    );
    // the levels of detail share the draws' line: the overlay keeps its height
    let _ = match &report.cells {
        Some(cells) => {
            let _ = write!(out, "; LOD");
            for count in &cells.lod_nodes[..cells.lod_levels.min(8)] {
                let _ = write!(out, " {count}");
            }
            writeln!(
                out,
                " ({})",
                if cells.lod_tinted {
                    "L: no tint"
                } else {
                    "L: tint"
                }
            )
        }
        None => writeln!(out),
    };
    // mipmaps and the ground under the cursor share a line, so the overlay keeps the height
    // milestone 6's had (the acceptance tests read the scene below it); since milestone 12 the
    // shadow maps' memory too, or with `K` the shadow casters per cascade instead
    match report.shadows {
        Some(shadows) if shadows.tinted => {
            let _ = write!(out, "shadows {:.0} MiB:", mib(shadows.bytes));
            let cascades = shadows.cascades.min(4);
            for ((terrain, meshes), draws) in shadows.triangles[..cascades]
                .iter()
                .zip(&shadows.cascade_draws)
            {
                let _ = write!(
                    out,
                    " {}+{}k/{draws}",
                    terrain.div_ceil(1000),
                    meshes.div_ceil(1000)
                );
            }
            let _ = writeln!(out, " tris/draws (K: no tint)");
        }
        shadows => {
            let mipmaps = if report.mipmaps {
                "mipmaps: on (M: off)"
            } else {
                "mipmaps: off (M: on)"
            };
            let _ = write!(out, "{mipmaps}; ");
            let _ = match report.ground {
                Some(point) => write!(
                    out,
                    "ground: {:.2}, {:.2}, {:.2}",
                    point.x, point.y, point.z
                ),
                None => write!(out, "ground: none"),
            };
            let _ = match shadows {
                Some(shadows) => writeln!(out, "; shadows {:.0} MiB (K: tint)", mib(shadows.bytes)),
                None => writeln!(out, "; shadows off"),
            };
        }
    }
    if let Some((position, tick)) = report.character {
        let _ = writeln!(
            out,
            "character: {:.2}, {:.2}, {:.2} at tick {tick}; steep ground {}",
            position.x,
            position.y,
            position.z,
            if report.unwalkable {
                "shown (G: hide)"
            } else {
                "hidden (G: show)"
            }
        );
    }
    if let Some(cells) = report.cells {
        let _ = write!(
            out,
            "cells: {} loaded, {} loading ({:.1} / {:.0} MiB)",
            cells.loaded,
            cells.loading,
            mib(cells.cell_bytes),
            mib(cells.budget)
        );
        let _ = match cells.character_cell {
            Some((x, z)) => writeln!(out, ", character in cell ({x}, {z})"),
            None => writeln!(out),
        };
        let _ = writeln!(
            out,
            "MiB: tex {:.1}, layers {:.1} (BC7 {:.1}), mesh {:.1}, horizon {:.1}; {}",
            mib(cells.textures),
            mib(cells.layers),
            mib(cells.compressed),
            mib(cells.meshes),
            mib(cells.horizon),
            if cells.outlined {
                "C: no cells"
            } else {
                "C: cells"
            }
        );
    }
    if let Some(network) = &report.network {
        let _ = writeln!(
            out,
            "online {}, tick {}, {} players, {:.1}/{:.1} kB/s in/out",
            network.server,
            network.tick,
            network.players,
            network.bytes_in_per_second / 1000.0,
            network.bytes_out_per_second / 1000.0
        );
        let round_trip = network
            .round_trip
            .map_or_else(|| "?".to_owned(), |rtt| format!("{:.0}", milliseconds(rtt)));
        let _ = writeln!(
            out,
            "round trip {round_trip} ms, ahead {:.1}, behind {:.1} ticks, {} corrections",
            network.lead, network.mirror_delay, network.corrections
        );
        if let Some(reason) = &network.lost {
            let _ = writeln!(out, "CONNECTION LOST: {reason}");
        }
    }
    if let Some(props) = report.props {
        let drawn: u32 = props.per_level.iter().sum();
        // the levels up to the coarsest drawn, at least one
        let levels = props
            .per_level
            .iter()
            .rposition(|&count| count > 0)
            .map_or(1, |last| last + 1);
        let _ = write!(out, "props: {drawn} drawn, LOD");
        for count in &props.per_level[..levels] {
            let _ = write!(out, " {count}");
        }
        let _ = writeln!(
            out,
            ", {} culled; kinds {}/{}, {:.1} MiB",
            props.culled,
            props.kinds_ready,
            props.kinds,
            mib(props.bytes)
        );
    }
    if let Some(far) = report.far {
        let _ = writeln!(
            out,
            "far: {} from {} cells, {} culled; impostors {}; {:.1} + {:.1} MiB",
            far.drawn,
            far.cells,
            far.culled,
            far.impostors,
            mib(far.bytes),
            mib(far.impostor_bytes)
        );
    }
    let _ = write!(out, "{context}; Café naïve: Latin-1 accents");
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn average_and_worst_cover_the_last_second() {
        let mut times = FrameTimes::default();
        times.record(MS * 500); // old: will leave the window
        for _ in 0..100 {
            times.record(MS * 10);
        }
        // the last 100 frames already fill the second, the 500 ms frame is gone
        assert_eq!(times.average(), MS * 10);
        assert_eq!(times.worst(), MS * 10);

        times.record(MS * 40);
        assert_eq!(times.worst(), MS * 40);
        assert!(times.average() > MS * 10);
    }

    #[test]
    fn no_frames_means_zero() {
        let times = FrameTimes::default();
        assert_eq!(times.average(), Duration::ZERO);
        assert_eq!(times.worst(), Duration::ZERO);
    }

    #[test]
    fn overlay_shows_every_statistic() {
        let report = FrameReport {
            average: MS * 20,
            worst: MS * 25,
            cpu: MS,
            gpu: Some(MS * 2),
            gpu_shadows: None,
            draw_calls: 7,
            triangles: 120,
            mipmaps: true,
            ground: None,
            character: None,
            unwalkable: false,
            cells: None,
            props: None,
            far: None,
            shadows: None,
            network: None,
            reproducible: false,
        };
        let mut out = String::new();
        write_overlay(&mut out, &report, "main scene");
        assert!(
            out.contains("frame 20.00 ms avg, 25.00 worst (50 fps); cpu 1.00 ms, gpu 2.00 ms"),
            "{out}"
        );
        assert!(out.contains("cpu 1.00 ms, gpu 2.00 ms"), "{out}");
        assert!(out.contains("7 draw calls, 120 triangles"), "{out}");
        assert!(out.contains("mipmaps: on"), "{out}");
        assert!(out.contains("Café naïve"), "{out}");
    }

    /// Milestone 9: the props drawn per level, the ones culled and their kinds' memory.
    #[test]
    fn overlay_shows_the_props() {
        let mut out = String::new();
        let report = FrameReport {
            props: Some(PropOverlay {
                per_level: [1200, 30, 4, 0, 0, 0, 0, 0],
                culled: 560,
                kinds_ready: 2,
                kinds: 3,
                bytes: 3 << 19,
            }),
            ..FrameReport::default()
        };
        write_overlay(&mut out, &report, "character");
        assert!(
            out.contains("props: 1234 drawn, LOD 1200 30 4, 560 culled; kinds 2/3, 1.5 MiB"),
            "{out}"
        );
        write_overlay(&mut out, &FrameReport::default(), "character");
        assert!(!out.contains("props:"), "{out}");
    }

    /// `[check: tint and overlay text tests]` (milestone 10): the far props drawn, the cells
    /// they came from, those culled and their records' memory. Changed by design (milestone
    /// 11): the line is shorter to make room for the impostors drawn and their atlases'
    /// memory (records + atlases).
    #[test]
    fn overlay_shows_the_far_props() {
        let mut out = String::new();
        let report = FrameReport {
            far: Some(FarOverlay {
                drawn: 23_456,
                cells: 312,
                culled: 4_100,
                bytes: 5 << 19,
                impostors: 21_000,
                impostor_bytes: 7 << 17,
            }),
            ..FrameReport::default()
        };
        write_overlay(&mut out, &report, "character");
        assert!(
            out.contains("far: 23456 from 312 cells, 4100 culled; impostors 21000; 2.5 + 0.9 MiB"),
            "{out}"
        );
        assert!(out.lines().all(|line| line.chars().count() <= 71), "{out}");
        write_overlay(&mut out, &FrameReport::default(), "character");
        assert!(!out.contains("far:"), "{out}");
    }

    /// `[check: shadow overlay and key tests]` (milestone 12): the shadow maps' memory, the
    /// shadow passes' GPU time (left out of captures), each cascade's triangles (the terrain's
    /// and the meshes', in thousands), their draws and `K`; "off" without shadows.
    #[test]
    fn overlay_shows_the_shadows() {
        let mut out = String::new();
        let shadows = ShadowOverlay {
            bytes: 48 << 20,
            triangles: [(98_304, 11_200), (120_000, 2_900), (151_552, 640), (0, 0)],
            cascades: 3,
            draws: 54,
            cascade_draws: [12, 20, 22, 0],
            tinted: false,
        };
        let report = FrameReport {
            gpu: Some(MS * 2),
            gpu_shadows: Some(MS / 4),
            shadows: Some(shadows),
            ..FrameReport::default()
        };
        write_overlay(&mut out, &report, "character");
        assert!(
            out.contains("mipmaps: off (M: on); ground: none; shadows 48 MiB (K: tint)"),
            "{out}"
        );
        assert!(!out.contains("99+12k"), "{out}");
        assert!(out.contains("gpu 2.00 ms, shadows 0.25"), "{out}");
        // no wider than milestone 9's widest line (71 characters) below the frame's line
        assert!(
            out.lines().skip(1).all(|line| line.chars().count() <= 71),
            "{out}"
        );
        // with `K`, the casters per cascade where the mipmaps were
        let captured = FrameReport {
            reproducible: true,
            shadows: Some(ShadowOverlay {
                tinted: true,
                ..shadows
            }),
            ..report
        };
        write_overlay(&mut out, &captured, "character");
        assert!(
            out.contains("shadows 48 MiB: 99+12k/12 120+3k/20 152+1k/22 tris/draws (K: no tint)"),
            "{out}"
        );
        assert!(!out.contains("mipmaps"), "{out}");
        assert!(out.lines().all(|line| line.chars().count() <= 71), "{out}");
        assert!(out.contains("cpu, gpu not in captures"), "{out}");
        write_overlay(&mut out, &FrameReport::default(), "character");
        assert!(out.contains("ground: none; shadows off"), "{out}");
    }

    /// Online, the server's address, its tick, the players in view and the bytes per second
    /// (milestone 13), and the round trip, how far ahead and behind the server the client draws
    /// and the corrections (milestone 14); a lost connection says so on a line of its own;
    /// offline, no such lines.
    #[test]
    fn the_overlay_shows_the_network_numbers() {
        let mut out = String::new();
        let network = NetworkOverlay {
            server: "127.0.0.1:7777".into(),
            lost: None,
            tick: 123_456,
            players: 21,
            bytes_in_per_second: 5_360.0,
            bytes_out_per_second: 64.0,
            round_trip: Some(Duration::from_millis(152)),
            lead: 3.54,
            mirror_delay: 3.04,
            corrections: 7,
        };
        let report = FrameReport {
            network: Some(network.clone()),
            ..FrameReport::default()
        };
        write_overlay(&mut out, &report, "character");
        assert!(
            out.contains("online 127.0.0.1:7777, tick 123456, 21 players, 5.4/0.1 kB/s in/out"),
            "{out}"
        );
        assert!(
            out.contains("round trip 152 ms, ahead 3.5, behind 3.0 ticks, 7 corrections"),
            "{out}"
        );
        assert!(!out.contains("LOST"), "{out}");
        assert!(out.lines().all(|line| line.chars().count() <= 71), "{out}");
        let lost = FrameReport {
            network: Some(NetworkOverlay {
                lost: Some("the server closed the connection".into()),
                ..network
            }),
            ..FrameReport::default()
        };
        write_overlay(&mut out, &lost, "character");
        assert!(
            out.contains("CONNECTION LOST: the server closed the connection"),
            "{out}"
        );
        write_overlay(&mut out, &FrameReport::default(), "character");
        assert!(!out.contains("online"), "{out}");
    }

    /// Milestone 5: the ground point under the cursor, or "none" when there is no hit.
    #[test]
    fn overlay_shows_the_ground_point_under_the_cursor() {
        let mut out = String::new();
        let pointed = FrameReport {
            ground: Some(Vec3::new(12.345, -0.5, 100.0)),
            ..FrameReport::default()
        };
        write_overlay(&mut out, &pointed, "main scene");
        assert!(out.contains("ground: 12.35, -0.50, 100.00"), "{out}");
        write_overlay(&mut out, &FrameReport::default(), "main scene");
        assert!(out.contains("ground: none"), "{out}");
        assert!(!out.contains("12.35"), "{out}");
    }

    /// Milestone 6: where the simulation has the character, at which tick, and whether the
    /// steep ground is outlined.
    #[test]
    fn overlay_shows_the_character_and_the_tick() {
        let mut out = String::new();
        let report = FrameReport {
            character: Some((Vec3::new(9.0, 0.25, -13.5), 41)),
            ..FrameReport::default()
        };
        write_overlay(&mut out, &report, "character");
        assert!(
            out.contains("character: 9.00, 0.25, -13.50 at tick 41; steep ground hidden (G: show)"),
            "{out}"
        );
        let shown = FrameReport {
            unwalkable: true,
            ..report
        };
        write_overlay(&mut out, &shown, "character");
        assert!(out.contains("steep ground shown (G: hide)"), "{out}");
        write_overlay(&mut out, &FrameReport::default(), "main scene");
        assert!(!out.contains("character:"), "{out}");
    }

    #[test]
    fn overlay_shows_whether_mipmaps_are_on() {
        let mut out = String::new();
        let off = FrameReport {
            mipmaps: false,
            ..FrameReport::default()
        };
        write_overlay(&mut out, &off, "main scene");
        assert!(out.contains("mipmaps: off"), "{out}");
        assert!(!out.contains("mipmaps: on"), "{out}");
    }

    #[test]
    fn reproducible_overlay_leaves_out_the_measured_times() {
        let report = FrameReport {
            cpu: MS * 3,
            gpu: Some(MS * 4),
            reproducible: true,
            ..FrameReport::default()
        };
        let mut out = String::new();
        write_overlay(&mut out, &report, "main scene");
        assert!(!out.contains("3.00") && !out.contains("4.00"), "{out}");
        assert!(out.contains("cpu, gpu not in captures"), "{out}");
    }

    #[test]
    fn overlay_shows_na_without_gpu_time() {
        let mut out = String::new();
        write_overlay(&mut out, &FrameReport::default(), "far view");
        assert!(out.contains("gpu n/a"), "{out}");
        assert!(out.contains("far view"), "{out}");
    }

    /// Milestone 7: the cells loaded and loading, their memory against the budget, the
    /// character's cell and the other assets' memory. Changed by design (milestone 8): the
    /// horizon map's memory joins the other assets' (the line shortened to fit), and the
    /// terrain's nodes by level of detail join the draws' line. Changed by design (milestone
    /// 10): the textures' and layers' memory names its BC7 part, the line shortened to keep
    /// the overlay's width.
    #[test]
    fn overlay_shows_the_cells_their_memory_and_the_characters_cell() {
        let mut out = String::new();
        let report = FrameReport {
            cells: Some(CellStats {
                loaded: 21,
                loading: 2,
                cell_bytes: 37 << 20,
                budget: 64 << 20,
                character_cell: Some((-1, 3)),
                textures: 1 << 20,
                layers: (13 << 20) / 10,
                compressed: (19 << 20) / 10,
                meshes: 1 << 19,
                horizon: 12 << 20,
                outlined: false,
                lod_nodes: [24, 36, 42, 30, 20, 12, 4, 0],
                lod_levels: 7,
                lod_tinted: false,
            }),
            ..FrameReport::default()
        };
        write_overlay(&mut out, &report, "character");
        assert!(
            out.contains("cells: 21 loaded, 2 loading (37.0 / 64 MiB), character in cell (-1, 3)"),
            "{out}"
        );
        assert!(
            out.contains("MiB: tex 1.0, layers 1.3 (BC7 1.9), mesh 0.5, horizon 12.0; C: cells"),
            "{out}"
        );
        assert!(
            out.contains("0 draw calls, 0 triangles; LOD 24 36 42 30 20 12 4 (L: tint)"),
            "{out}"
        );
        // no line longer than the 1280-pixel capture holds at text scale 2 (16 px a glyph);
        // milestone 10: the memory line no wider than milestone 9's widest line (71
        // characters), or the overlay's backdrop would cover pixels the tests read
        assert!(out.lines().all(|line| line.chars().count() <= 80), "{out}");
        let memory = out
            .lines()
            .find(|line| line.starts_with("MiB:"))
            .expect("a line");
        assert!(memory.chars().count() <= 71, "{memory}");
        // frame and cpu (one line since milestone 10), draws, mipmaps and ground (and since
        // milestone 12 the shadows), the two of the cells, the view and the accents: the overlay
        // keeps its height
        assert_eq!(out.lines().count(), 6, "{out}");
        write_overlay(&mut out, &FrameReport::default(), "main scene");
        assert!(!out.contains("cells:"), "{out}");
    }
}
