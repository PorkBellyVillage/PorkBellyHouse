use super::plot::{self, Frame};
use resvg::{tiny_skia, usvg};
use slint::Color;
use std::{
    fmt::Write as _,
    fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}
pub(super) fn csv(f: &Frame, mut dst: impl Write) -> io::Result<()> {
    write!(dst,"\u{feff}timestamp,source,receiver_serial,packet_loss_pct,receiver_signal_dbm,data_rate_kB_s\r\n")?;
    let ids = f.devices.iter().map(|d| quoted(&d.id)).collect::<Vec<_>>();
    for t in f.start..=f.end {
        let stamp = plot::time(t, "%Y-%m-%dT%H:%M:%S%:z");
        for (d, id) in f.devices.iter().zip(&ids) {
            write!(dst, "{stamp},{},{id}", if f.live { "live" } else { "demo" })?;
            for v in d.data.point(t).unwrap_or_default() {
                write!(dst, ",")?;
                if let Some(v) = v {
                    write!(dst, "{v}")?;
                }
            }
            write!(dst, "\r\n")?;
        }
    }
    dst.flush()
}
fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn label(s: &mut String, x: f32, y: f32, size: u32, color: &str, txt: &str, anchor: &str) {
    let _ = write!(
        s,
        "<text x='{x}' y='{y}' font-size='{size}' fill='{color}' text-anchor='{anchor}'>{}</text>",
        esc(txt)
    );
}
fn svg(f: &Frame) -> (String, u32, u32) {
    let width = if f.narrow { 900 } else { 1320 };
    let w = width as f32;
    let cols = (width as usize / 310).max(1);
    let mut y = 104. + 24. * f.devices.len().div_ceil(cols) as f32;
    let mut body = String::new();
    let ink = hex(f.palette.ink);
    let muted = hex(f.palette.muted);
    let line = hex(f.palette.line);
    let panel = hex(f.palette.panel);
    label(
        &mut body,
        28.,
        43.,
        27,
        &ink,
        &f.lang.text("Link dashboard"),
        "start",
    );
    let range = format!(
        "{}  —  {}    ·    {}",
        plot::time(f.start, "%Y-%m-%d %H:%M:%S %:z"),
        plot::time(f.end, "%Y-%m-%d %H:%M:%S %:z"),
        f.lang.text(if f.live {
            "Live receivers"
        } else {
            "Simulated data"
        })
    );
    label(&mut body, 28., 72., 16, &muted, &range, "start");
    for (i, d) in f.devices.iter().enumerate() {
        let x = 28. + (i % cols) as f32 * ((w - 56.) / cols as f32);
        let top = 98. + (i / cols) as f32 * 24.;
        let _ = write!(
            body,
            "<circle cx='{x}' cy='{}' r='5' fill='{}'/>",
            top - 5.,
            hex(d.color)
        );
        label(
            &mut body,
            x + 13.,
            top,
            14,
            &ink,
            &format!("{}  {}", d.name, if d.name == d.id { "" } else { &d.id }),
            "start",
        );
    }
    let ticks = f.ticks();
    for p in &f.charts {
        let major = p.metric == 0;
        let half = !major && !f.narrow;
        let cw = if half { (w - 68.) / 2. } else { w - 56. };
        let ch = if major { 225. } else { 180. };
        let x = if half && p.metric == 2 { 40. + cw } else { 28. };
        let _=write!(body,"<rect x='{x}' y='{y}' width='{cw}' height='{ch}' rx='12' fill='{panel}' stroke='{line}'/>");
        label(&mut body, x + 16., y + 29., 18, &ink, &p.title, "start");
        if major {
            label(
                &mut body,
                x + cw - 16.,
                y + 28.,
                13,
                &muted,
                &f.lang.text("Line · mean     Tint · peak"),
                "end",
            );
        }
        let gx = x + 56.;
        let gy = y + 47.;
        let gw = cw - 78.;
        let gh = ch - 80.;
        for (i, tick) in p.labels().iter().enumerate() {
            let at = gy + gh * i as f32 / 2.;
            let _ = write!(body, "<path d='M{gx} {at}h{gw}' stroke='{line}'/>");
            label(&mut body, gx - 9., at + 4., 13, &muted, tick, "end");
        }
        let _ = write!(body, "<g transform='translate({gx} {gy})' fill='none'>");
        for trace in &p.traces {
            for (values, opacity, weight) in [(&trace.peak, 0.42, 3.), (&trace.mean, 1., 1.8)] {
                let d = plot::path(values, gw - 1., gh - 2.);
                if !d.is_empty() {
                    let _=write!(body,"<path d='{d}' stroke='{}' stroke-opacity='{opacity}' stroke-width='{weight}'/>",hex(trace.color));
                }
            }
        }
        body.push_str("</g>");
        for (i, t) in ticks.iter().enumerate() {
            label(
                &mut body,
                gx + gw * i as f32 / 2.,
                gy + gh + 20.,
                13,
                &muted,
                t,
                ["start", "middle", "end"][i],
            );
        }
        if p.empty {
            label(
                &mut body,
                gx + gw / 2.,
                gy + gh / 2. - 5.,
                14,
                &muted,
                &f.lang.text("No samples in this interval"),
                "middle",
            );
        }
        if !half || p.metric == 2 {
            y += ch + 12.;
        }
    }
    let height = y.ceil() as u32 + 16;
    (format!("<svg xmlns='http://www.w3.org/2000/svg' width='{width}' height='{height}'><rect width='100%' height='100%' fill='{}'/><g font-family='Microsoft YaHei, Noto Sans CJK SC, DejaVu Sans, sans-serif'>{body}</g></svg>",hex(f.palette.bg)),width,height)
}
pub(super) fn png(f: &Frame) -> io::Result<Vec<u8>> {
    let (svg, w, h) = svg(f);
    let mut options = usvg::Options::default();
    let mut paths = Vec::new();
    if let Some(win) = std::env::var_os("WINDIR") {
        let fonts = PathBuf::from(win).join("Fonts");
        paths.push(fonts.join("msyh.ttc"));
        paths.push(fonts.join("segoeui.ttf"));
    }
    for file in [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ] {
        paths.push(file.into());
    }
    for path in paths {
        if let Ok(bytes) = fs::read(path) {
            options.fontdb_mut().load_font_data(bytes);
        }
    }
    if options.fontdb.faces().next().is_none() {
        return Err(io::Error::other("No chart font available"));
    }
    let tree = usvg::Tree::from_str(&svg, &options).map_err(io::Error::other)?;
    let mut pix = tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| io::Error::other("Image dimensions exceed the renderer limit"))?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut pix.as_mut());
    pix.encode_png().map_err(io::Error::other)
}
pub fn save(f: &Frame, path: &Path, format: &str) -> io::Result<()> {
    // Publish only a fully written file, preserving an existing export on failure.
    let tmp = path.with_file_name(format!(
        ".pbh-export-{}-{}.tmp",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = (|| {
        let mut buf = BufWriter::new(file);
        if format == "csv" {
            csv(f, &mut buf)?;
        } else {
            buf.write_all(&png(f)?)?;
        }
        buf.flush()?;
        drop(buf);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
#[cfg(windows)]
pub fn choose(name: &str, ext: &str) -> io::Result<Option<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::UI::{Controls::Dialogs::*, WindowsAndMessaging::GetForegroundWindow};
    let mut file = vec![0u16; 32768];
    for (p, c) in file.iter_mut().zip(name.encode_utf16()) {
        *p = c;
    }
    let filter: Vec<_> = format!("{} (*.{ext})\0*.{ext}\0\0", ext.to_uppercase())
        .encode_utf16()
        .collect();
    let suffix: Vec<_> = format!("{ext}\0").encode_utf16().collect();
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = unsafe { GetForegroundWindow() };
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrDefExt = suffix.as_ptr();
    dialog.lpstrFile = file.as_mut_ptr();
    dialog.nMaxFile = file.len() as u32;
    dialog.Flags = OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;
    if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        return if code == 0 {
            Ok(None)
        } else {
            Err(io::Error::other(format!("File picker: {code}")))
        };
    }
    Ok(Some(
        OsString::from_wide(&file[..file.iter().position(|v| *v == 0).unwrap_or(file.len())])
            .into(),
    ))
}
#[cfg(not(windows))]
pub fn choose(name: &str, ext: &str) -> io::Result<Option<PathBuf>> {
    let output = std::process::Command::new("zenity")
        .args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            &format!("--filename={name}"),
            &format!("--file-filter=*.{ext}"),
        ])
        .output()?;
    Ok(output
        .status
        .success()
        .then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim_end())))
}
