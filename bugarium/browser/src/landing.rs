use crate::{Screen, State, terrarium};
use rune::{Beat, Color, Cx, El, Pixels, Sequence, Tx, el};
use std::time::Duration;

const REST: f64 = 3.;
const RUN: f64 = 0.54;
// Griffy Regular at 72 pt, rasterized at 2x. The g descends below the floor.
const BASE: f32 = 57.;
const MASK: &[u8; 624 * 168] = include_bytes!("../art/Bugarium.alpha");

#[derive(Default)]
pub struct Landing {
    pointer: Option<(f32, f32)>,
    last_move: f64,
    next_visit: f64,
    visitor: Option<Visitor>,
}

struct Visitor {
    start: f64,
    offset: rune::Live<[f32; 2]>,
    species: usize,
    path: Path,
}

enum Path {
    Enter(Option<(f32, f32)>),
    Leave((f32, f32)),
    Search(f32, f32),
}

impl Landing {
    pub fn entered(&mut self, now: f64) {
        *self = Self {
            last_move: now,
            next_visit: now + 9.,
            ..Self::default()
        };
    }

    fn visit(&mut self, now: f64, path: Path, flock: &mut terrarium::Flock) {
        self.visitor = Some(Visitor {
            start: now,
            offset: rune::Live::new([0., 0.]),
            species: flock.random() % 3,
            path,
        });
        self.next_visit = now + 9. + (flock.random() % 8) as f64;
    }

    pub fn search(&mut self, now: f64, flock: &mut terrarium::Flock) {
        // Snapshot before the header springs to the top of the results.
        let [x, y, w, h] = flock.search;
        let [left, top, ..] = flock.bounds;
        self.visit(
            now,
            Path::Search(x - left + w * 0.76, y - top + h - 6.),
            flock,
        );
    }

    fn moved(
        &mut self,
        point: (f32, f32),
        now: f64,
        shadow: (f32, f32),
        flock: &mut terrarium::Flock,
    ) {
        if self.pointer == Some(point) {
            return;
        }
        if now - self.last_move >= REST && self.visitor.is_none() && now + 6. >= self.next_visit {
            self.visit(now, Path::Leave(shadow), flock);
        }
        self.last_move = now;
        self.pointer = Some(point);
    }
}

pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if s.screen == Screen::Detail || s.hide_bugs {
        s.landing.visitor = None;
        return terrarium::poll(s, now, tx);
    }
    let home = &mut s.landing;
    let mut changed = false;
    if s.screen == Screen::Start && home.visitor.is_none() {
        if home.next_visit == 0. {
            home.next_visit = now + 9.;
        }
        let due = home.next_visit.max(home.last_move + REST);
        if now < due {
            tx.wake_after(Duration::from_secs_f64(due - now));
            return false;
        }
        changed = true;
        home.visit(now, Path::Enter(home.pointer), &mut s.flock);
    }
    let Some(run) = &mut home.visitor else {
        return false;
    };
    if now - run.start >= RUN
        || (s.screen == Screen::Results && !matches!(run.path, Path::Search(..)))
    {
        changed = true;
        home.visitor = None;
        if s.screen == Screen::Start {
            tx.wake_after(Duration::from_secs_f64((home.next_visit - now).max(0.)));
        }
    } else {
        run.update(now, s.flock.bounds[2]);
        tx.wake_after(Duration::from_secs_f64(1. / 120.));
    }
    changed
}

fn shadow(pointer: Option<(f32, f32)>, window: (f32, f32)) -> (f32, f32) {
    let Some((x, y)) = pointer else {
        return (99., -32.);
    };
    let across = (1. - 2. * x / window.0).clamp(-1., 1.);
    // Foreshorten the cast on the floor, especially with the light over the letters.
    let depth = ((y - window.1 * 0.36) / (window.1 * 0.55)).clamp(0., 1.);
    (134. * across, -10. - 12. * across.abs() - 20. * depth)
}

fn floor_mask() -> Pixels {
    // Flip at the baseline. The further a stroke falls from its foot, the softer it gets.
    let rows = BASE as usize * 2;
    let mut rgba = Vec::with_capacity(624 * rows * 4);
    for (i, row) in MASK.as_chunks::<624>().0[..rows].iter().rev().enumerate() {
        let t = i as f32 / rows as f32;
        let radius = (2. + 14. * t * t) as usize;
        for x in 0usize..624 {
            let samples = &row[x.saturating_sub(radius)..(x + radius + 1).min(624)];
            let mean = samples.iter().map(|&a| a as f32).sum::<f32>() / samples.len() as f32;
            let peak = *samples.iter().max().unwrap() as f32;
            let density = mean + (peak - mean) * (1. - t);
            let fade = (1. - t * 1.22).max(0.);
            rgba.extend([255, 255, 255, (density * fade) as u8]);
        }
    }
    Pixels::from_rgba(624, rows as u32, rgba)
}

fn word_position(window: (f32, f32), search_height: f32) -> ((f32, f32), f32) {
    let (w, h) = window;
    let scale = 1_f32.min(w / 440.).min((h - search_height) / 384.);
    ((w / 2., (h - search_height) / 2. - 80. * scale), scale)
}

// Use the same pool of light for the backdrop and the ink. Limit its travel
// so there is still light on the word when the pointer reaches a window edge.
fn light_source(s: &State, cx: &Cx<State>, search_height: f32) -> (f32, f32) {
    let (center, _) = word_position(cx.window_size(), search_height);
    let (x, y) = s
        .landing
        .pointer
        .filter(|_| !cx.is_reduced_motion() && !cx.system_reduced_motion())
        .unwrap_or((center.0 - 70., center.1 - 90.));
    (
        center.0 + 200. * ((x - center.0) / 300.).tanh(),
        center.1 + 110. * ((y - center.1) / 230.).tanh(),
    )
}

fn shelf() -> Pixels {
    // The top catches light up to the baseline. A narrow lip shades the face below.
    let mut data = Vec::with_capacity(512 * 512 * 4);
    for row in 0..512 {
        let depth = (row as f32 - 256.) / 2.;
        let intensity = if depth < 0. {
            0.7 * (depth / 30.).exp()
        } else {
            -0.16 * (-depth / 17.).exp() - 0.06 * (-depth / 2.).exp()
        };
        for col in 0..512 {
            let x = (col as f32 - 256.) / 256.;
            let feather = (1. - x * x).powi(3) * (1. - (depth / 128.).powi(2)).powi(2);
            let tone = intensity * feather;
            let mut pixel = if tone < 0. {
                [72, 80, 82, 0]
            } else {
                [255, 254, 249, 0]
            };
            pixel[3] = (tone.abs() * 255.) as u8;
            data.extend(pixel);
        }
    }
    Pixels::from_rgba(512, 512, data)
}

pub fn backlight(s: &State, cx: &Cx<State>, search_height: f32) -> El {
    thread_local! {
        static SHELF: Pixels = shelf();
        static LIGHT: Pixels = Pixels::from_rgba(256,256,(0..256*256).flat_map(|i| {
            let x = (i%256) as f32 / 127.5 - 1.;
            let y = (i/256) as f32 / 127.5 - 1.;
            let strength = (1. - x*x - y*y).max(0.).powi(3);
            [255,255,255,(255.*strength) as u8]
        }).collect());
    }
    let (x, y) = light_source(s, cx, search_height);
    let dark = cx.system_dark();
    let wash = LIGHT.with(|light| {
        el().key("landing-light")
            .inert()
            .absolute(x - 480., y - 340.)
            .size(960., 680.)
            .pixels(light)
            .pixels_tint(if dark {
                Color::srgb(0x438e84).alpha(0.13)
            } else {
                Color::srgb(0xfffef8).alpha(0.6)
            })
    });
    let ((cx, cy), scale) = word_position(cx.window_size(), search_height);
    if dark || scale < 0.4 {
        return wash;
    }
    let baseline = cy + (BASE - 42.) * scale;
    // A little indirect shade on the shelf, opposite the pointer's light.
    let shade = LIGHT.with(|light| {
        let drift = (cx - x) * 0.34;
        el().pixels(light)
            .pixels_tint(Color::srgb(0x364942).alpha(0.065))
            .absolute(cx + drift - 303. * scale, baseline - 52. * scale)
            .size(606. * scale, 76. * scale)
    });
    let plane = SHELF.with(|pixels| {
        el().pixels(pixels)
            .absolute(cx - 520. * scale, baseline - 128. * scale)
            .size(1040. * scale, 256. * scale)
    });
    let pool = LIGHT.with(|light| {
        el().pixels(light)
            .pixels_tint(Color::srgb(0xfffef5).alpha(0.68))
            .absolute(x - 360. * scale, baseline + (y - cy) * 0.10 - 68. * scale)
            .size(720. * scale, 100. * scale)
    });
    el().key("landing-surface")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .inert()
        .child(wash)
        .child(pool)
        .child(plane)
        .child(shade)
}

fn lit_word(source: (f32, f32), scale: f32, dark: bool) -> El {
    // Expand the silhouette by one Retina pixel, preserving fine counters.
    thread_local! {
        static RIM: Pixels = Pixels::from_rgba(624,168,(0..MASK.len()).flat_map(|i| {
            let alpha = if i < 624 || i >= MASK.len()-624 { 0 } else {
                MASK[i-624].max(MASK[i+624]).max(MASK[i-1]).max(MASK[i+1])
            };
            [255,255,255,alpha]
        }).collect());
        static FACE: Pixels = Pixels::new();
        static LAST: std::cell::Cell<Option<((f32,f32),bool)>> = const {std::cell::Cell::new(None)};
        static INK: Vec<usize> = (0..MASK.len()).filter(|&i| MASK[i]!=0).collect();
    }
    let edge = dark.then(|| {
        RIM.with(|mask| {
            el().size(312. * scale, 84. * scale)
                .absolute(0., 0.)
                .pixels(mask)
                .pixels_tint(Color::srgb(0xf5c575).alpha(0.78))
        })
    });
    let face = FACE.with(|pixels| {
        let key = Some((source, dark));
        if LAST.replace(key) != key {
            let (base, lift) = if dark {
                ([171., 182., 175.], [84., 69., 57.])
            } else {
                ([12., 33., 36.], [40., 60., 51.])
            };
            let mut rgba = vec![0; MASK.len() * 4];
            INK.with(|indices| {
                for &i in indices {
                    let x = ((i % 624) as f32 * 0.5 - 156. - source.0) / 176.;
                    let y = ((i / 624) as f32 * 0.5 - 42. - source.1) / 134.;
                    let light = 1. / (1. + x * x + y * y);
                    rgba[i * 4] = (base[0] + lift[0] * light) as u8;
                    rgba[i * 4 + 1] = (base[1] + lift[1] * light) as u8;
                    rgba[i * 4 + 2] = (base[2] + lift[2] * light) as u8;
                    rgba[i * 4 + 3] = MASK[i];
                }
            });
            pixels.set(624, 168, rgba);
        }
        el().size(312. * scale, 84. * scale)
            .absolute(0., 0.)
            .pixels(pixels)
    });
    el().absolute(0., 0.)
        .size(312. * scale, 84. * scale)
        .children(edge)
        .child(face)
}

fn glow(mask: &Pixels, scale: f32, moving: bool) -> El {
    let halo = |radius, color| {
        el().size(312. * scale, 84. * scale)
            .absolute(0., 0.)
            .pixels(mask)
            .pixels_tint(color)
            .blur(radius * scale)
    };
    let light = el()
        .key("wordmark-glow")
        .absolute(0., 0.)
        .size(312. * scale, 84. * scale)
        .child(halo(23., Color::srgb(0x35bdb2).alpha(0.85)))
        .child(halo(5., Color::srgb(0x9affdf).alpha(0.55)));
    if !moving {
        return light.opacity(0.65);
    }
    light.sequence(
        Sequence::new(
            const {
                &[
                    Beat::new(0.).opacity(0.38),
                    Beat::new(0.7).opacity(0.46),
                    Beat::new(2.1).opacity(0.91),
                    Beat::new(2.8).opacity(1.),
                    Beat::new(3.8).opacity(0.91),
                    Beat::new(5.8).opacity(0.46),
                    Beat::new(6.8).opacity(0.38),
                ]
            },
        )
        .repeating()
        .fps(24.),
    )
}

pub fn decorate(mut root: El, s: &State, cx: &Cx<State>, search_height: f32) -> El {
    let (w, h) = cx.window_size();
    let (center, scale) = word_position((w, h), search_height);
    if scale < 0.4 {
        return root;
    }
    let moving = !cx.is_reduced_motion() && !cx.system_reduced_motion();
    let offset = shadow(s.landing.pointer.filter(|_| moving), (w, h));
    if moving {
        root = root.on_pointer_move_local(move |s: &mut State, p, tx| {
            if s.hide_bugs {
                s.landing.pointer = Some((p.x, p.y));
                return;
            }
            s.landing
                .moved((p.x, p.y), tx.clock(), offset, &mut s.flock);
        });
    }
    thread_local! {
        static MARK: Pixels = Pixels::from_rgba(624, 168, MASK
            .iter().flat_map(|&a| [255, 255, 255, a]).collect());
        static CAST: Pixels = floor_mask();
    }
    let mut mark = el()
        .key("landing-wordmark")
        .size(312. * scale, 84. * scale)
        .absolute(center.0 - 156. * scale, center.1 - 42. * scale)
        .inert();
    let (x, y) = light_source(s, cx, search_height);
    let word = lit_word(
        ((x - center.0) / scale, (y - center.1) / scale),
        scale,
        cx.system_dark(),
    );
    if cx.system_dark() {
        mark = mark.child(MARK.with(|mask| glow(mask, scale, moving)));
    } else {
        let shade = Color::srgb(0x182725);
        let floor = CAST.with(|mask| {
            el().size(312. * scale, BASE * scale)
                .absolute(0., BASE * scale)
                .pixels(mask)
                .pixels_tint(shade.alpha(0.43))
                .origin(0., 0.)
                .transform_matrix([1., 0., offset.0 / BASE, offset.1 / BASE, 0., 0.])
                .blur(0.65 * scale)
        });
        let contact = el()
            .size(302. * scale, 3. * scale)
            .absolute(5. * scale, (BASE - 1.) * scale)
            .fill(shade.alpha(0.24))
            .blur(4. * scale);
        mark = mark.child(contact).child(floor);
    }
    if moving
        && !s.hide_bugs
        && let Some(run) = &s.landing.visitor
    {
        let side = run.route(w).0.signum();
        // Clip at a downstroke: the sprite disappears behind the B or m.
        let seam = if side < 0. { 13. } else { 289. };
        let start = if side < 0. { w } else { 0. };
        let passage = el()
            .key("shelf-runner")
            .mount_whole()
            .transition(rune::Transition::none())
            .absolute(seam * scale - start, -h * 0.5)
            .size(w, h)
            .clip_rounded(0.)
            .inert()
            .child(run.sprite(
                start - side * 15. * scale,
                h * 0.5 + (BASE - 9.) * scale,
                w,
                scale,
            ));
        mark = mark.child(passage);
    }
    root.child(mark.child(word.key("wordmark-ink")))
}

pub fn search_overlay(root: El, s: &State, moving: bool) -> El {
    if moving
        && !s.hide_bugs
        && let Some(run) = &s.landing.visitor
        && let Path::Search(x, y) = run.path
    {
        return root.child(run.sprite(x, y, s.flock.bounds[2], 1.).key("search-escape"));
    }
    root
}

impl Visitor {
    // Drive the sprite directly. A scurrying bug shouldn't rebuild the results list.
    fn update(&self, now: f64, width: f32) {
        let progress = ((now - self.start) / RUN).clamp(0., 1.) as f32;
        let t = if matches!(self.path, Path::Enter(_)) {
            1. - progress
        } else {
            progress
        };
        let travel = t * (0.54 + 0.46 * t);
        let stride = (t * 41.).sin() * 1.7;
        let (dx, dy) = self.route(width);
        let bend = (t * std::f32::consts::PI).sin() * 17.;
        self.offset.set([dx * travel, dy * travel + stride - bend]);
    }

    fn route(&self, width: f32) -> (f32, f32) {
        match self.path {
            Path::Search(x, _) => (width - x + 32., 112.),
            Path::Enter(pointer) => {
                let side = if pointer.is_some_and(|(x, _)| x > width / 2.) {
                    -1.
                } else {
                    1.
                };
                (side * (width / 2. + 32.), -96.)
            }
            Path::Leave((dx, _)) => (if dx < 0. { -1. } else { 1. } * (width / 2. + 32.), -96.),
        }
    }

    fn sprite(&self, x: f32, y: f32, width: f32, scale: f32) -> El {
        let (dx, dy) = self.route(width);
        let heading = if matches!(self.path, Path::Enter(_)) {
            -dx
        } else {
            dx
        };
        el().inert()
            .transition(rune::Transition::none())
            .mount_whole()
            .size(20., 17.)
            .absolute(x - 10., y - 8.)
            .live_offset(&self.offset)
            .child(
                el().size(20., 17.)
                    .scale_xy(scale * heading.signum(), scale)
                    .rotate((dy / dx).atan())
                    .child(terrarium::runner(self.species)),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_escape_clears_the_window_without_stopping_at_a_fixed_distance() {
        for width in [620., 1080., 2160.] {
            let x = width * 0.7;
            let visitor = Visitor {
                start: 0.,
                offset: rune::Live::new([0., 0.]),
                path: Path::Search(x, 300.),
                species: 0,
            };
            let mut previous = 0.;
            for frame in 0..=60 {
                visitor.update(RUN * frame as f64 / 60., width);
                let dx = visitor.offset.get()[0];
                assert!(dx >= previous);
                previous = dx;
            }
            assert!(x + previous > width + 15.);
        }
    }

    #[test]
    fn light_swings_across_the_floor_without_crossing_the_baseline() {
        let window = (1080., 760.);
        assert!(shadow(None, window).1 < 0.);
        for y in [-200., 0., 380., 760., 1000.] {
            let (left, depth) = shadow(Some((0., y)), window);
            let (right, _) = shadow(Some((1080., y)), window);
            assert!(left > 0. && right == -left);
            assert!((-42. ..0.).contains(&depth));
        }
        assert_eq!(shadow(Some((540., 270.)), window), (0., -10.));
    }

    #[test]
    fn movement_after_rest_reveals_one_bug_and_search_replaces_it() {
        let mut home = Landing::default();
        let mut flock = terrarium::Flock::default();
        home.entered(10.);
        home.moved((1., 2.), 11., (0., 0.), &mut flock);
        home.moved((1., 2.), 15., (1., 1.), &mut flock);
        assert!(home.visitor.is_none());
        home.moved((3., 4.), 15., (18., -90.), &mut flock);
        home.moved((5., 6.), 15.1, (30., -100.), &mut flock);
        assert!(matches!(
            home.visitor.as_ref().unwrap().path,
            Path::Leave((18., -90.))
        ));
        flock.search = [20., 200., 100., 40.];
        home.search(15.2, &mut flock);
        assert!(matches!(
            home.visitor.unwrap().path,
            Path::Search(96., 234.)
        ));
    }
}
