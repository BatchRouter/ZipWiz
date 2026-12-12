use eframe::egui::{
    Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, emath::GuiRounding, vec2,
};

/// Symbols for labeled archive controls and the member list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Icon {
    Open,
    Create,
    Extract,
    Add,
    Test,
    Recovery,
    Delete,
    Rename,
    Edit,
    Up,
    Folder,
    Archive,
    Search,
    Close,
    Lock,
    Check,
    Chevron,
    ChevronDown,
    Help,
    File,
    Text,
    Image,
    Audio,
    Video,
    Code,
    Table,
}

/// Center a vector symbol in a 16–20 point icon slot. The widget supplies
/// its own accessible label, foreground and accent, including disabled colors.
pub(crate) fn paint(
    painter: &Painter,
    rect: Rect,
    icon: Icon,
    foreground: Color32,
    accent: Color32,
) {
    if !rect.is_finite() || !rect.is_positive() {
        return;
    }
    let side = rect.width().min(rect.height()).min(20.0);
    let unit = side / 20.0;
    let canvas = Canvas {
        painter,
        origin: (rect.center() - vec2(side, side) * 0.5)
            .round_to_pixels(painter.pixels_per_point()),
        unit,
        ink: Stroke::new(1.55 * unit, foreground),
        accent: Stroke::new(1.55 * unit, accent),
        tint: accent.gamma_multiply(0.20),
    };

    match icon {
        Icon::Open => {
            canvas.outline(&[
                (2.8, 15.9),
                (2.8, 5.3),
                (7.5, 5.3),
                (9.5, 7.3),
                (15.8, 7.3),
                (15.8, 9.5),
            ]);
            canvas.tinted_polygon(&[(5.4, 9.5), (18.0, 9.5), (15.7, 16.8), (2.8, 16.8)]);
            canvas.detail(&[(5.5, 9.5), (17.7, 9.5)]);
        }
        Icon::Create => {
            canvas.outline(&[
                (14.0, 8.3),
                (14.0, 6.7),
                (10.6, 3.3),
                (4.1, 3.3),
                (4.1, 16.7),
                (11.4, 16.7),
            ]);
            canvas.outline(&[(10.6, 3.3), (10.6, 6.7), (14.0, 6.7)]);
            canvas.detail(&[(10.6, 12.6), (17.0, 12.6)]);
            canvas.detail(&[(13.8, 9.4), (13.8, 15.8)]);
        }
        Icon::Extract => {
            canvas.tray();
            canvas.detail(&[(10.0, 12.8), (10.0, 3.3)]);
            canvas.detail(&[(6.7, 6.6), (10.0, 3.3), (13.3, 6.6)]);
        }
        Icon::Add => {
            canvas.tray();
            canvas.detail(&[(10.0, 3.0), (10.0, 12.6)]);
            canvas.detail(&[(6.7, 9.3), (10.0, 12.6), (13.3, 9.3)]);
        }
        Icon::Test => {
            canvas.tinted_polygon(&[
                (4.0, 5.1),
                (10.0, 3.1),
                (16.0, 5.1),
                (16.0, 10.1),
                (14.4, 13.9),
                (10.0, 17.1),
                (5.6, 13.9),
                (4.0, 10.1),
            ]);
            canvas.check();
        }
        Icon::Recovery => {
            canvas.outline(&[
                (15.7, 7.1),
                (14.4, 5.1),
                (12.3, 3.8),
                (10.0, 3.4),
                (7.5, 3.8),
                (5.4, 5.1),
                (3.9, 7.2),
                (3.4, 9.8),
                (3.7, 12.1),
                (5.0, 14.3),
                (7.2, 15.8),
                (9.8, 16.4),
                (12.3, 16.0),
                (14.6, 14.7),
                (16.1, 12.5),
            ]);
            canvas.detail(&[(12.6, 6.8), (16.4, 7.9), (17.2, 4.1)]);
            canvas.polygon(
                &[(10.1, 7.1), (12.6, 9.7), (10.1, 12.3), (7.6, 9.7)],
                canvas.tint,
                canvas.accent,
            );
        }
        Icon::Delete => {
            canvas.outline(&[(5.1, 6.9), (5.7, 16.5), (14.3, 16.5), (14.9, 6.9)]);
            canvas.outline(&[(3.7, 6.2), (16.3, 6.2)]);
            canvas.outline(&[(7.5, 6.0), (7.5, 3.6), (12.5, 3.6), (12.5, 6.0)]);
            canvas.detail(&[(8.4, 9.3), (8.6, 13.8)]);
            canvas.detail(&[(11.6, 9.3), (11.4, 13.8)]);
        }
        Icon::Rename => {
            canvas.frame((3.0, 5.9), (17.0, 14.1), 2);
            canvas.outline(&[(5.4, 10.0), (8.5, 10.0)]);
            canvas.detail(&[(12.2, 8.0), (12.2, 12.0)]);
            canvas.detail(&[(10.9, 8.0), (13.5, 8.0)]);
            canvas.detail(&[(10.9, 12.0), (13.5, 12.0)]);
        }
        Icon::Edit => {
            canvas.tinted_polygon(&[
                (4.1, 16.8),
                (4.8, 12.6),
                (13.3, 4.1),
                (16.5, 7.3),
                (8.0, 15.8),
            ]);
            canvas.detail(&[(11.4, 6.0), (14.6, 9.2)]);
            canvas.outline(&[(4.9, 12.7), (7.9, 15.7)]);
        }
        Icon::Up => {
            canvas.outline(&[(4.3, 16.2), (15.7, 16.2)]);
            canvas.detail(&[(10.0, 13.5), (10.0, 4.0)]);
            canvas.detail(&[(6.0, 8.0), (10.0, 4.0), (14.0, 8.0)]);
        }
        Icon::Folder => {
            canvas.rect_fill((3.4, 8.1), (16.6, 15.9));
            canvas.outline(&[
                (2.7, 15.8),
                (2.7, 5.2),
                (8.3, 5.2),
                (10.1, 7.0),
                (17.3, 7.0),
                (17.3, 15.8),
                (16.4, 16.7),
                (3.6, 16.7),
                (2.7, 15.8),
            ]);
            canvas.detail(&[(3.5, 9.3), (16.5, 9.3)]);
        }
        Icon::Archive => {
            canvas.frame((4.0, 3.3), (16.0, 16.7), 2);
            canvas.detail(&[
                (9.1, 4.0),
                (9.1, 5.8),
                (11.0, 5.8),
                (11.0, 7.3),
                (9.1, 7.3),
                (9.1, 8.8),
                (11.0, 8.8),
                (11.0, 10.4),
            ]);
            canvas.polygon(
                &[(10.9, 10.8), (12.4, 12.4), (10.9, 14.0), (9.4, 12.4)],
                canvas.tint,
                canvas.accent,
            );
        }
        Icon::Search => {
            canvas
                .painter
                .circle_stroke(canvas.point((8.4, 8.5)), 4.5 * canvas.unit, canvas.ink);
            canvas.detail(&[(11.8, 12.0), (16.3, 16.5)]);
        }
        Icon::Close => {
            canvas.outline(&[(5.5, 5.5), (14.5, 14.5)]);
            canvas.detail(&[(14.5, 5.5), (5.5, 14.5)]);
        }
        Icon::Lock => {
            canvas.outline(&[
                (6.5, 9.0),
                (6.5, 6.4),
                (7.1, 4.8),
                (8.3, 3.8),
                (10.0, 3.4),
                (11.7, 3.8),
                (12.9, 4.8),
                (13.5, 6.4),
                (13.5, 9.0),
            ]);
            canvas.frame((4.5, 8.8), (15.5, 16.7), 2);
            canvas.dot((10.0, 12.4), 1.0);
            canvas.detail(&[(10.0, 13.1), (10.0, 14.4)]);
        }
        Icon::Check => {
            canvas.painter.circle_filled(
                canvas.point((10.0, 10.0)),
                6.3 * canvas.unit,
                canvas.tint,
            );
            canvas
                .painter
                .circle_stroke(canvas.point((10.0, 10.0)), 6.3 * canvas.unit, canvas.ink);
            canvas.check();
        }
        Icon::Chevron => canvas.outline(&[(7.6, 5.7), (12.1, 10.0), (7.6, 14.3)]),
        Icon::ChevronDown => canvas.outline(&[(5.7, 7.6), (10.0, 12.1), (14.3, 7.6)]),
        Icon::Help => {
            canvas
                .painter
                .circle_stroke(canvas.point((10.0, 10.0)), 6.7 * canvas.unit, canvas.ink);
            canvas.detail(&[
                (7.6, 7.4),
                (8.2, 6.2),
                (9.9, 5.8),
                (11.5, 6.1),
                (12.3, 7.2),
                (12.2, 8.3),
                (11.3, 9.2),
                (10.1, 10.1),
                (10.1, 11.1),
            ]);
            canvas.dot((10.1, 13.5), 0.85);
        }
        Icon::File => canvas.document(),
        Icon::Text => {
            canvas.document();
            canvas.detail(&[(7.1, 9.4), (13.1, 9.4)]);
            canvas.detail(&[(7.1, 12.0), (13.1, 12.0)]);
            canvas.detail(&[(7.1, 14.6), (11.2, 14.6)]);
        }
        Icon::Image => {
            canvas.frame((3.2, 4.3), (16.8, 15.7), 2);
            canvas.dot((7.0, 7.8), 0.95);
            canvas.detail(&[
                (4.3, 13.8),
                (7.8, 10.8),
                (10.0, 12.8),
                (12.8, 9.4),
                (15.8, 12.8),
            ]);
        }
        Icon::Audio => {
            canvas.document();
            canvas.detail(&[(9.2, 13.9), (9.2, 9.7), (13.0, 8.8), (13.0, 12.8)]);
            canvas.dot((8.1, 14.0), 1.18);
            canvas.dot((11.9, 12.9), 1.18);
        }
        Icon::Video => {
            canvas.frame((3.2, 4.3), (16.8, 15.7), 2);
            canvas.polygon(
                &[(8.5, 7.6), (12.6, 10.0), (8.5, 12.4)],
                canvas.accent.color,
                Stroke::NONE,
            );
        }
        Icon::Code => {
            canvas.document();
            canvas.detail(&[(8.7, 9.7), (6.5, 12.0), (8.7, 14.3)]);
            canvas.detail(&[(11.3, 9.7), (13.5, 12.0), (11.3, 14.3)]);
        }
        Icon::Table => {
            canvas.document();
            canvas.detail(&[
                (6.9, 14.9),
                (6.9, 9.1),
                (13.1, 9.1),
                (13.1, 14.9),
                (6.9, 14.9),
            ]);
            canvas.detail(&[(6.9, 12.0), (13.1, 12.0)]);
            canvas.detail(&[(10.0, 9.1), (10.0, 14.9)]);
        }
    }
}

type Point = (f32, f32);

struct Canvas<'a> {
    painter: &'a Painter,
    origin: Pos2,
    unit: f32,
    ink: Stroke,
    accent: Stroke,
    tint: Color32,
}

impl Canvas<'_> {
    fn point(&self, (x, y): Point) -> Pos2 {
        self.origin + vec2(x, y) * self.unit
    }

    fn stroke(&self, points: &[Point], stroke: Stroke) {
        if let [a, b] = points {
            self.painter
                .line_segment([self.point(*a), self.point(*b)], stroke);
        } else {
            let points = points.iter().map(|point| self.point(*point)).collect();
            self.painter.add(Shape::line(points, stroke));
        }
    }

    fn outline(&self, points: &[Point]) {
        self.stroke(points, self.ink);
    }

    fn detail(&self, points: &[Point]) {
        self.stroke(points, self.accent);
    }

    fn polygon(&self, points: &[Point], fill: Color32, stroke: Stroke) {
        let points = points.iter().map(|point| self.point(*point)).collect();
        self.painter
            .add(Shape::convex_polygon(points, fill, stroke));
    }

    fn tinted_polygon(&self, points: &[Point]) {
        self.polygon(points, self.tint, self.ink);
    }

    fn dot(&self, center: Point, radius: f32) {
        self.painter
            .circle_filled(self.point(center), radius * self.unit, self.accent.color);
    }

    fn rect_fill(&self, min: Point, max: Point) {
        self.painter.rect_filled(
            Rect::from_min_max(self.point(min), self.point(max)),
            0,
            self.tint,
        );
    }

    fn frame(&self, min: Point, max: Point, radius: u8) {
        self.painter.rect(
            Rect::from_min_max(self.point(min), self.point(max)),
            (f32::from(radius) * self.unit).round() as u8,
            self.tint,
            self.ink,
            StrokeKind::Middle,
        );
    }

    fn check(&self) {
        self.detail(&[(6.7, 10.2), (8.9, 12.4), (13.2, 8.1)]);
    }

    fn document(&self) {
        self.outline(&[
            (4.9, 16.9),
            (4.9, 3.1),
            (11.3, 3.1),
            (15.1, 6.9),
            (15.1, 16.9),
            (4.9, 16.9),
        ]);
        self.polygon(
            &[(11.3, 3.2), (15.0, 6.9), (11.3, 6.9)],
            self.tint,
            Stroke::NONE,
        );
        self.outline(&[(11.3, 3.1), (11.3, 6.9), (15.1, 6.9)]);
    }

    fn tray(&self) {
        self.rect_fill((4.1, 13.5), (15.9, 16.6));
        self.outline(&[(3.6, 12.0), (3.6, 17.0), (16.4, 17.0), (16.4, 12.0)]);
    }
}
