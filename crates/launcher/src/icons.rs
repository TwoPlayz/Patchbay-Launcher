//! Line icons, drawn on a grid of 24 units.

use crate::theme;
use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, pos2, vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Stop,
    Search,
    Instances,
    Mods,
    Log,
    Faders,
    Info,
    Back,
    Refresh,
    Folder,
    Trash,
    Plus,
    Download,
    Check,
    Warning,
    Cross,
    Copy,
    People,
    Person,
    External,
    Pencil,
    Globe,
    Menu,
}

enum Part {
    Line(&'static [(f32, f32)]),
    Filled(&'static [(f32, f32)]),
    Circle(f32, f32, f32),
    Dot(f32, f32),
    /// Middle, radius, start and end in turns, clockwise from the right.
    Arc(f32, f32, f32, f32, f32),
}

impl Icon {
    fn parts(self) -> &'static [Part] {
        use Part::{Arc, Circle, Dot, Filled, Line};
        match self {
            Self::Play => &[Filled(&[(7.0, 4.5), (19.5, 12.0), (7.0, 19.5)])],
            Self::Stop => &[Filled(&[
                (5.5, 5.5),
                (18.5, 5.5),
                (18.5, 18.5),
                (5.5, 18.5),
            ])],
            Self::Search => &[Circle(10.5, 10.5, 6.0), Line(&[(15.0, 15.0), (20.0, 20.0)])],
            Self::Instances => &[
                Line(&[
                    (12.0, 3.5),
                    (21.0, 8.0),
                    (12.0, 12.5),
                    (3.0, 8.0),
                    (12.0, 3.5),
                ]),
                Line(&[(3.0, 12.0), (12.0, 16.5), (21.0, 12.0)]),
                Line(&[(3.0, 16.0), (12.0, 20.5), (21.0, 16.0)]),
            ],
            // A plug: what gets put into the game.
            Self::Mods => &[
                Line(&[(9.0, 3.0), (9.0, 8.0)]),
                Line(&[(15.0, 3.0), (15.0, 8.0)]),
                Line(&[(6.0, 8.0), (18.0, 8.0), (18.0, 12.0)]),
                Line(&[(6.0, 8.0), (6.0, 12.0)]),
                Arc(12.0, 12.0, 6.0, 0.0, 0.5),
                Line(&[(12.0, 18.0), (12.0, 21.5)]),
            ],
            Self::Log => &[
                Line(&[(4.0, 6.0), (20.0, 6.0)]),
                Line(&[(4.0, 10.0), (15.0, 10.0)]),
                Line(&[(4.0, 14.0), (18.0, 14.0)]),
                Line(&[(4.0, 18.0), (11.0, 18.0)]),
            ],
            Self::Faders => &[
                Line(&[(6.0, 4.0), (6.0, 20.0)]),
                Line(&[(12.0, 4.0), (12.0, 20.0)]),
                Line(&[(18.0, 4.0), (18.0, 20.0)]),
                Line(&[(3.5, 14.5), (8.5, 14.5)]),
                Line(&[(9.5, 8.0), (14.5, 8.0)]),
                Line(&[(15.5, 16.5), (20.5, 16.5)]),
            ],
            Self::Info => &[
                Circle(12.0, 12.0, 8.5),
                Line(&[(12.0, 11.0), (12.0, 16.5)]),
                Dot(12.0, 7.8),
            ],
            Self::Back => &[
                Line(&[(20.0, 12.0), (4.5, 12.0)]),
                Line(&[(11.0, 5.5), (4.5, 12.0), (11.0, 18.5)]),
            ],
            Self::Refresh => &[
                Arc(12.0, 12.0, 7.5, 0.0, 0.8),
                Line(&[(12.3, 1.6), (14.3, 4.9), (10.8, 6.4)]),
            ],
            Self::Folder => &[Line(&[
                (3.5, 6.0),
                (9.5, 6.0),
                (11.5, 8.5),
                (20.5, 8.5),
                (20.5, 18.5),
                (3.5, 18.5),
                (3.5, 6.0),
            ])],
            Self::Trash => &[
                Line(&[(4.0, 6.5), (20.0, 6.5)]),
                Line(&[(9.0, 6.5), (9.0, 3.5), (15.0, 3.5), (15.0, 6.5)]),
                Line(&[(6.0, 6.5), (7.0, 20.5), (17.0, 20.5), (18.0, 6.5)]),
                Line(&[(10.2, 10.5), (10.5, 16.5)]),
                Line(&[(13.8, 10.5), (13.5, 16.5)]),
            ],
            Self::Plus => &[
                Line(&[(12.0, 5.0), (12.0, 19.0)]),
                Line(&[(5.0, 12.0), (19.0, 12.0)]),
            ],
            Self::Download => &[
                Line(&[(12.0, 3.5), (12.0, 15.0)]),
                Line(&[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)]),
                Line(&[(4.0, 16.0), (4.0, 20.0), (20.0, 20.0), (20.0, 16.0)]),
            ],
            Self::Check => &[Line(&[(4.5, 12.5), (10.0, 18.0), (19.5, 6.5)])],
            Self::Warning => &[
                Line(&[(12.0, 3.5), (21.5, 20.0), (2.5, 20.0), (12.0, 3.5)]),
                Line(&[(12.0, 9.5), (12.0, 14.0)]),
                Dot(12.0, 17.0),
            ],
            Self::Cross => &[
                Line(&[(6.0, 6.0), (18.0, 18.0)]),
                Line(&[(18.0, 6.0), (6.0, 18.0)]),
            ],
            Self::Copy => &[
                Line(&[
                    (8.5, 8.5),
                    (20.0, 8.5),
                    (20.0, 20.0),
                    (8.5, 20.0),
                    (8.5, 8.5),
                ]),
                Line(&[
                    (15.5, 8.5),
                    (15.5, 4.0),
                    (4.0, 4.0),
                    (4.0, 15.5),
                    (8.5, 15.5),
                ]),
            ],
            Self::People => &[
                Circle(8.5, 8.5, 3.5),
                Arc(8.5, 20.0, 6.0, 0.5, 1.0),
                Circle(17.0, 9.5, 2.7),
                Arc(17.0, 20.0, 4.8, 0.62, 1.0),
            ],
            Self::Person => &[Circle(12.0, 8.0, 4.0), Arc(12.0, 20.5, 7.0, 0.5, 1.0)],
            Self::External => &[
                Line(&[(13.0, 4.0), (20.0, 4.0), (20.0, 11.0)]),
                Line(&[(20.0, 4.0), (11.0, 13.0)]),
                Line(&[
                    (9.0, 5.0),
                    (4.0, 5.0),
                    (4.0, 20.0),
                    (19.0, 20.0),
                    (19.0, 15.0),
                ]),
            ],
            Self::Globe => &[
                Circle(12.0, 12.0, 8.5),
                Line(&[(3.5, 12.0), (20.5, 12.0)]),
                Line(&[
                    (12.0, 3.5),
                    (8.6, 7.5),
                    (7.8, 12.0),
                    (8.6, 16.5),
                    (12.0, 20.5),
                ]),
                Line(&[
                    (12.0, 3.5),
                    (15.4, 7.5),
                    (16.2, 12.0),
                    (15.4, 16.5),
                    (12.0, 20.5),
                ]),
            ],
            Self::Menu => &[
                Line(&[(5.0, 7.0), (19.0, 7.0)]),
                Line(&[(5.0, 12.0), (19.0, 12.0)]),
                Line(&[(5.0, 17.0), (19.0, 17.0)]),
            ],
            Self::Pencil => &[Line(&[
                (4.0, 20.0),
                (5.0, 15.5),
                (16.0, 4.5),
                (19.5, 8.0),
                (8.5, 19.0),
                (4.0, 20.0),
            ])],
        }
    }

    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let scale = rect.width() / 24.0;
        let at = |(x, y): (f32, f32)| rect.min + vec2(x, y) * scale;
        let stroke = theme::stroke((1.8 * scale).max(1.2), color);
        for part in self.parts() {
            match *part {
                Part::Line(points) => {
                    let points: Vec<Pos2> = points.iter().copied().map(at).collect();
                    // Round ends, which also closes the gap where two lines meet.
                    for end in [points[0], points[points.len() - 1]] {
                        painter.circle_filled(end, stroke.width / 2.0, color);
                    }
                    painter.add(Shape::line(points, stroke));
                }
                Part::Filled(points) => {
                    let points = points.iter().copied().map(at).collect();
                    painter.add(Shape::convex_polygon(points, color, stroke));
                }
                Part::Circle(x, y, radius) => {
                    painter.circle_stroke(at((x, y)), radius * scale, stroke);
                }
                Part::Dot(x, y) => {
                    painter.circle_filled(at((x, y)), 1.2 * scale, color);
                }
                Part::Arc(x, y, radius, from, to) => {
                    let points = (0..=24).map(|step| {
                        let turn = from + (to - from) * step as f32 / 24.0;
                        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
                        at((x, y)) + pos2(cos, sin).to_vec2() * radius * scale
                    });
                    painter.add(Shape::line(points.collect(), stroke));
                }
            }
        }
    }
}
