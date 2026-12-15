use eframe::egui::*;

#[derive(Clone, Copy)]
pub(super) enum Glyph { Wave, Home, Chat, Music, Editor, Folder, Settings, Plus, Chevron, User, Arrow, Play, Pause, Stop, SkipBack, SkipNext, Volume, Scissors, Copy, Trash, Undo, Redo }

pub(super) fn draw(p: &Painter, rect: Rect, glyph: Glyph, color: Color32) {
    let r = Rect::from_center_size(rect.center(), Vec2::splat(rect.width().min(rect.height())));
    let point = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
    let stroke = Stroke::new((r.width() * 0.075).clamp(1.2, 2.6), color);
    let path = |points: &[(f32, f32)]| p.add(Shape::line(points.iter().map(|&(x,y)| point(x,y)).collect(), stroke));
    let circle = |x, y, radius: f32| p.circle_stroke(point(x,y), radius*r.width(), stroke);
    match glyph {
        Glyph::Wave => { for (i,h) in [0.18_f32,0.48,0.78,0.36,0.62,0.22].iter().enumerate() {
            let x = 0.12 + i as f32*0.15; p.line_segment([point(x,0.5-h/2.),point(x,0.5+h/2.)],stroke);
        } }
        Glyph::Home => { path(&[(0.08,0.44),(0.5,0.09),(0.92,0.44)]); path(&[(0.2,0.38),(0.2,0.9),(0.8,0.9),(0.8,0.38)]); path(&[(0.42,0.9),(0.42,0.62),(0.58,0.62),(0.58,0.9)]); }
        Glyph::Chat => { path(&[(0.19,0.14),(0.78,0.14),(0.91,0.28),(0.91,0.65),(0.78,0.78),(0.41,0.78),(0.18,0.92),(0.21,0.75),(0.09,0.63),(0.09,0.28),(0.19,0.14)]); }
        Glyph::Music => { path(&[(0.38,0.75),(0.38,0.18),(0.86,0.08),(0.86,0.63)]); path(&[(0.38,0.37),(0.86,0.27)]); circle(0.23,0.76,0.14); circle(0.71,0.64,0.14); }
        Glyph::Editor => { for (y,x) in [(0.22,0.36),(0.5,0.68),(0.78,0.43)] { path(&[(0.08,y),(0.92,y)]); p.circle_filled(point(x,y),r.width()*0.11,color); } }
        Glyph::Folder => { path(&[(0.07,0.8),(0.07,0.18),(0.39,0.18),(0.5,0.32),(0.93,0.32),(0.93,0.8),(0.07,0.8)]); }
        Glyph::Settings => { circle(0.5,0.5,0.32); circle(0.5,0.5,0.12); for i in 0..8 { let a=i as f32*std::f32::consts::TAU/8.; path(&[(0.5+a.cos()*0.32,0.5+a.sin()*0.32),(0.5+a.cos()*0.45,0.5+a.sin()*0.45)]); } }
        Glyph::Plus => { path(&[(0.15,0.5),(0.85,0.5)]); path(&[(0.5,0.15),(0.5,0.85)]); }
        Glyph::Chevron => { path(&[(0.36,0.15),(0.68,0.5),(0.36,0.85)]); }
        Glyph::Arrow => { path(&[(0.08,0.5),(0.87,0.5),(0.58,0.19)]); path(&[(0.87,0.5),(0.58,0.81)]); }
        Glyph::User => { circle(0.5,0.29,0.17); path(&[(0.16,0.88),(0.19,0.69),(0.36,0.55),(0.64,0.55),(0.81,0.69),(0.84,0.88)]); }
        Glyph::Play => { p.add(Shape::convex_polygon(vec![point(0.27,0.12),point(0.85,0.5),point(0.27,0.88)],color,Stroke::NONE)); }
        Glyph::Pause => { for x in [0.3,0.65] { p.rect_filled(Rect::from_min_max(point(x,0.18),point(x+0.13,0.82)),1,color); } }
        Glyph::Stop => { p.rect_filled(Rect::from_min_max(point(0.2,0.2),point(0.8,0.8)),1,color); }
        Glyph::SkipBack | Glyph::SkipNext => { let (a,b)=if matches!(glyph,Glyph::SkipBack){(0.72,0.24)}else{(0.28,0.76)}; p.add(Shape::convex_polygon(vec![point(a,0.17),point(b,0.5),point(a,0.83)],color,Stroke::NONE)); path(&[(b,0.15),(b,0.85)]); }
        Glyph::Volume => { path(&[(0.08,0.36),(0.28,0.36),(0.51,0.16),(0.51,0.84),(0.28,0.64),(0.08,0.64),(0.08,0.36)]); path(&[(0.67,0.31),(0.75,0.5),(0.67,0.69)]); path(&[(0.81,0.19),(0.92,0.5),(0.81,0.81)]); }
        Glyph::Scissors => { circle(0.24,0.27,0.14); circle(0.24,0.73,0.14); path(&[(0.36,0.34),(0.88,0.82)]); path(&[(0.36,0.66),(0.88,0.18)]); }
        Glyph::Copy => { path(&[(0.15,0.66),(0.15,0.1),(0.68,0.1),(0.68,0.29)]); p.rect_stroke(Rect::from_min_max(point(0.33,0.3),point(0.88,0.89)),2,stroke,StrokeKind::Inside); }
        Glyph::Trash => { path(&[(0.1,0.23),(0.9,0.23)]); path(&[(0.32,0.23),(0.32,0.09),(0.68,0.09),(0.68,0.23)]); path(&[(0.23,0.25),(0.3,0.89),(0.7,0.89),(0.77,0.25)]); }
        Glyph::Undo | Glyph::Redo => { let (a,b)=if matches!(glyph,Glyph::Undo){(0.18,0.83)}else{(0.82,0.17)}; path(&[(a,0.17),(a,0.49),(b,0.49),(b,0.83)]); path(&[(a,0.49),(0.5,0.22)]); }
    }
}

pub(super) fn button(ui: &mut Ui, glyph: Glyph, title: &str, size: Vec2, fill: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if response.hovered() && fill == Color32::TRANSPARENT { super::theme::ELEVATED } else { fill };
        p.rect_filled(rect, 6, bg);
        draw(p, Rect::from_center_size(rect.center(), Vec2::splat(17.)), glyph,
            if ui.is_enabled() { super::theme::TEXT } else { super::theme::DIM });
    }
    response.on_hover_text(title).on_hover_cursor(CursorIcon::PointingHand)
}
