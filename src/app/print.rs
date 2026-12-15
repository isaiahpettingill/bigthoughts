use super::*;
use std::{
    io::Write,
    process::Stdio,
    sync::mpsc::{self, TryRecvError},
};

fn submit(png: &[u8]) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
$bytes = [Convert]::FromBase64String([Console]::In.ReadToEnd())
$stream = [IO.MemoryStream]::new($bytes)
$image = [Drawing.Image]::FromStream($stream)
$doc = [Drawing.Printing.PrintDocument]::new()
$doc.DocumentName = 'BigThoughts'
$doc.DefaultPageSettings.Landscape = $image.Width -gt $image.Height
$doc.add_PrintPage({ param($sender, $event)
    $bounds = $event.MarginBounds
    $scale = [Math]::Min($bounds.Width / $image.Width, $bounds.Height / $image.Height)
    $w = [int]($image.Width * $scale)
    $h = [int]($image.Height * $scale)
    $event.Graphics.DrawImage($image, ($bounds.X + [int](($bounds.Width - $w) / 2)), ($bounds.Y + [int](($bounds.Height - $h) / 2)), $w, $h)
    $event.HasMorePages = $false
})
$dialog = [Windows.Forms.PrintDialog]::new()
$dialog.Document = $doc
$dialog.UseEXDialog = $true
if ($dialog.ShowDialog() -eq [Windows.Forms.DialogResult]::OK) { $doc.Print() }
"#;
        let mut command = crate::background_command("powershell.exe");
        command.args(["-NoProfile", "-STA", "-Command", script]);
        command
    };
    #[cfg(not(target_os = "windows"))]
    let mut command = {
        let mut command = crate::background_command("lp");
        command.args(["-t", "BigThoughts", "-o", "fit-to-page", "-"]);
        command
    };
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut writer = child.stdin.take().ok_or("Printer input unavailable")?;
    #[cfg(target_os = "windows")]
    let written = {
        let mut encoder =
            base64::write::EncoderWriter::new(writer, &base64::engine::general_purpose::STANDARD);
        encoder
            .write_all(png)
            .and_then(|()| encoder.finish().map(drop))
    };
    #[cfg(not(target_os = "windows"))]
    let written = writer.write_all(png);
    #[cfg(not(target_os = "windows"))]
    drop(writer);
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(if error.trim().is_empty() {
            "Print command failed".into()
        } else {
            error.trim().into()
        });
    }
    written.map_err(|e| e.to_string())
}

impl BigThoughts {
    pub(super) fn print_map(&mut self, ctx: &egui::Context) {
        if self.print_job.is_some() || !self.tabs.editing() {
            return;
        }
        self.finish_writer();
        self.commit();
        let work = self.work.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.print_job = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(crate::export::print_image(&work).and_then(|png| submit(&png)));
            ctx.request_repaint();
        });
    }
    pub(super) fn poll_print(&mut self) {
        let Some(rx) = &self.print_job else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(_) => Err("Print worker stopped".into()),
        };
        self.print_job = None;
        if let Err(error) = result {
            self.notice = Some(format!("Print: {error}"));
        }
    }
}
