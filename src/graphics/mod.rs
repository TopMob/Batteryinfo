use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::HDC,
        },
    },
    core::Result,
};
use windows_numerics::Vector2;
mod text;
pub use text::Align;

pub type Point = (f32, f32);
pub type Color = u32;
pub fn rgba(rgb: u32, opacity: u8) -> u32 {
    rgb & 0xFFFFFF | (opacity as u32) << 24
}
fn color(c: Color) -> D2D1_COLOR_F {
    let f = |v: u32| (v & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: f(c >> 16),
        g: f(c >> 8),
        b: f(c),
        a: if c >> 24 == 0 { 1. } else { f(c >> 24) },
    }
}
fn vec((x, y): Point) -> Vector2 {
    Vector2 { X: x, Y: y }
}

#[derive(Clone, Copy, Debug)]
pub struct Rect(pub f32, pub f32, pub f32, pub f32);
impl Rect {
    pub fn has(self, (x, y): Point) -> bool {
        x >= self.0 && x < self.0 + self.2 && y >= self.1 && y < self.1 + self.3
    }
    fn raw(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.0,
            top: self.1,
            right: self.0 + self.2,
            bottom: self.1 + self.3,
        }
    }
    fn rounded(self, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.raw(),
            radiusX: r,
            radiusY: r,
        }
    }
    pub fn inset(self, n: f32) -> Self {
        Self(self.0 + n, self.1 + n, self.2 - n * 2., self.3 - n * 2.)
    }
}

pub struct Canvas {
    factory: ID2D1Factory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    fonts: text::Fonts,
}
impl Canvas {
    pub fn new() -> Result<Self> {
        // SAFETY: all Direct2D objects are created, used and dropped on the window thread.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                ..Default::default()
            })?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&color(0), None)?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.,
                    ..Default::default()
                },
                None,
            )?;
            Ok(Self {
                factory,
                target,
                brush,
                round,
                fonts: text::Fonts::new()?,
            })
        }
    }
    // The caller owns a valid DC from BeginPaint or a selected DIB until EndDraw.
    pub unsafe fn frame(
        &self,
        dc: HDC,
        size: RECT,
        dpi: f32,
        draw: impl FnOnce(&Self) -> Result<()>,
    ) -> Result<()> {
        unsafe {
            self.target.BindDC(dc, &size)?;
            self.target.SetDpi(dpi, dpi);
            self.target.BeginDraw();
            self.target.Clear(Some(&color(0x100F19)));
            let result = draw(self);
            self.target.EndDraw(None, None)?;
            result
        }
    }
    fn paint(&self, c: Color) -> &ID2D1SolidColorBrush {
        // SAFETY: the target consumes each brush before the next change, on this thread.
        unsafe { self.brush.SetColor(&color(c)) };
        &self.brush
    }
    pub fn fill(&self, b: Rect, r: f32, c: Color) {
        // SAFETY: geometry and brush are live for the duration of this call.
        unsafe {
            self.target
                .FillRoundedRectangle(&b.rounded(r), self.paint(c))
        }
    }
    pub fn border(&self, b: Rect, r: f32, c: Color) {
        // SAFETY: only borrowed resources of this canvas.
        unsafe {
            self.target
                .DrawRoundedRectangle(&b.inset(0.5).rounded(r), self.paint(c), 1., None)
        }
    }
    pub fn dot(&self, p: Point, r: f32, c: Color) {
        // SAFETY: no pointer retained by the render target.
        unsafe {
            self.target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: vec(p),
                    radiusX: r,
                    radiusY: r,
                },
                self.paint(c),
            )
        }
    }
    pub fn clip(&self, b: Rect, draw: impl FnOnce() -> Result<()>) -> Result<()> {
        // SAFETY: balance clip stack even on a failed draw.
        unsafe {
            self.target
                .PushAxisAlignedClip(&b.raw(), D2D1_ANTIALIAS_MODE_ALIASED)
        };
        let result = draw();
        unsafe { self.target.PopAxisAlignedClip() };
        result
    }
    pub fn line(&self, a: Point, b: Point, width: f32, c: Color) {
        // SAFETY: brush and style belong to the same factory.
        unsafe {
            self.target
                .DrawLine(vec(a), vec(b), self.paint(c), width, &self.round)
        }
    }
    fn gradient(
        &self,
        a: Point,
        b: Point,
        from: Color,
        to: Color,
    ) -> Result<ID2D1LinearGradientBrush> {
        // SAFETY: stop collection takes a copy of the input slice.
        unsafe {
            let stops = self.target.CreateGradientStopCollection(
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.,
                        color: color(from),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.,
                        color: color(to),
                    },
                ],
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            self.target.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: vec(a),
                    endPoint: vec(b),
                },
                None,
                &stops,
            )
        }
    }
    pub fn panel(&self, b: Rect, r: f32, from: Color, to: Color) -> Result<()> {
        let grad = self.gradient((b.0, b.1), (b.0 + b.2, b.1 + b.3 * 0.56), from, to)?;
        // SAFETY: gradient was created on this target.
        unsafe { self.target.FillRoundedRectangle(&b.rounded(r), &grad) };
        Ok(())
    }
    fn path(&self, points: &[Point], closed: bool) -> Result<ID2D1PathGeometry> {
        // SAFETY: one figure per sink, closed before using the path.
        unsafe {
            let path = self.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(vec(points[0]), D2D1_FIGURE_BEGIN_FILLED);
            for &p in &points[1..] {
                sink.AddLine(vec(p));
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            sink.Close()?;
            Ok(path)
        }
    }
    pub fn polygon(&self, points: &[Point], c: Color) -> Result<()> {
        // SAFETY: the path lives through FillGeometry.
        unsafe {
            self.target
                .FillGeometry(&self.path(points, true)?, self.paint(c), None)
        };
        Ok(())
    }
    pub fn stroke(&self, points: &[Point], width: f32, c: Color) -> Result<()> {
        // SAFETY: target, style and path come from the same factory.
        unsafe {
            self.target.DrawGeometry(
                &self.path(points, false)?,
                self.paint(c),
                width,
                &self.round,
            )
        };
        Ok(())
    }
    pub fn area(&self, points: &[Point], bottom: f32, c: Color) -> Result<()> {
        let first = points[0];
        let last = points[points.len() - 1];
        let mut poly = points.to_vec();
        poly.extend([(last.0, bottom), (first.0, bottom)]);
        let top = points.iter().map(|p| p.1).fold(bottom, f32::min);
        let grad = self.gradient((0., top), (0., bottom), rgba(c, 62), rgba(c, 3))?;
        // SAFETY: all objects live through the synchronous drawing call.
        unsafe {
            self.target
                .FillGeometry(&self.path(&poly, true)?, &grad, None)
        };
        self.stroke(points, 2.5, c)
    }
    pub fn text(
        &self,
        b: Rect,
        s: &str,
        size: u8,
        bold: bool,
        c: Color,
        align: Align,
    ) -> Result<()> {
        let format = self.fonts.format(size, bold, align)?;
        let chars: Vec<_> = s.encode_utf16().collect();
        // SAFETY: DrawText borrows the UTF-16 slice synchronously.
        unsafe {
            self.target.DrawText(
                &chars,
                &format,
                &b.raw(),
                self.paint(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            )
        };
        Ok(())
    }
}
