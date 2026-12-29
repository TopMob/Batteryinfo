use super::*;
use std::io::Write;

// Off-screen DIB with exactly the same Direct2D/DirectWrite path as WM_PAINT.
pub fn snapshots(live: bool) -> Result<()> {
    let g = Canvas::new()?;
    for (width, height) in [(1080, 790), MIN] {
        for dpi in [96, 120, 144] {
            let px = |n| (n * dpi + 48) / 96;
            let (w, h) = (px(width), px(height));
            let mut bits = std::ptr::null_mut();
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            // SAFETY: the top-down BGRA DIB owns 4*w*h bytes. Flush writes before
            // reading it, restore the original selection before releasing the handles.
            unsafe {
                let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
                let dc = CreateCompatibleDC(None);
                if dc.is_invalid() {
                    let _ = DeleteObject(bitmap.into());
                    return Err(Error::from_thread());
                }
                let old = SelectObject(dc, bitmap.into());
                let result = (|| -> Result<()> {
                    let mut view = View {
                        data: crate::app::Dashboard::demo(),
                        ..Default::default()
                    };
                    if live {
                        let mut reader = battery::Reader::default();
                        let reading = reader.read();
                        let eta = crate::analytics::adaptive::Predictor::default()
                            .update(&reading, false);
                        view.data = crate::app::Dashboard::default();
                        view.data.apply(crate::monitoring::Update::Poll {
                            reading,
                            saved: true,
                            eta,
                        });
                    }
                    let paint = |v: &View, name: &str| -> Result<()> {
                        g.frame(
                            dc,
                            RECT {
                                right: w,
                                bottom: h,
                                ..Default::default()
                            },
                            dpi as f32,
                            |g| v.draw(g, Layout::new(width as f32, height as f32)),
                        )?;
                        GdiFlush().ok()?;
                        let buf =
                            std::slice::from_raw_parts(bits.cast::<u8>(), (4 * w * h) as usize);
                        let mut out =
                            std::fs::File::create(format!("rust-{width}-{dpi}{name}.bmp"))?;
                        out.write_all(b"BM")?;
                        for field in [54 + 4 * w * h, 0, 54, 40, w, -h, 0x200001, 0, 0, 0, 0, 0, 0]
                        {
                            out.write_all(&field.to_le_bytes())?;
                        }
                        out.write_all(buf)?;
                        Ok(())
                    };
                    paint(&view, "")?;
                    if !live {
                        for (page, name) in [
                            (Page::Sessions, "-sessions"),
                            (Page::Health, "-health"),
                            (Page::Log, "-log"),
                            (Page::Settings, "-settings"),
                        ] {
                            view.demo_page(page);
                            paint(&view, name)?;
                            if page == Page::Health {
                                view.scroll = 9999.;
                                paint(&view, "-capacity")?;
                            }
                            if page == Page::Log {
                                view.change(Action::Calendar);
                                paint(&view, "-calendar")?;
                                view.change(Action::Cancel);
                            }
                        }
                        view.change(Action::Navigate(Page::Overview));
                        view.change(Action::Export);
                        view.count_demo();
                        paint(&view, "-export")?;
                        view.change(Action::Span(4));
                        view.count_demo();
                        paint(&view, "-period")?;
                        view.change(Action::Cancel);
                    }
                    if width == 1080 && dpi == 120 {
                        paint(
                            &View {
                                mouse: Some((720., 450.)),
                                ..view
                            },
                            "-hover",
                        )?;
                    }
                    Ok(())
                })();
                SelectObject(dc, old);
                let _ = DeleteObject(bitmap.into());
                let _ = DeleteDC(dc);
                result?;
            }
        }
    }
    Ok(())
}
