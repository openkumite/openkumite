//! A video made from inside a game (native): the program once more in a process of its own (video.rs: the game goes on
//! meanwhile), its progress shown, and Cancel.

use egui::{Align2, Color32, RichText};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use web_time::Instant;

/// "m:ss".
fn minutes(s: u64) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

/// How the export goes: frames done of all, then its end.
#[derive(Default)]
struct Progress {
    done: u64,
    all: u64,
    finished: Option<Result<(), String>>,
}

/// The export running in its own process.
pub struct Export {
    child: Option<Child>,
    progress: Arc<Mutex<Progress>>,
    pub out: PathBuf,
    title: String,
    started: Instant,
}

pub enum StatusAction {
    Cancel,
    Show,
    Close,
}

impl Export {
    /// Start it: this program again, with `args`.
    pub fn run(title: String, args: &[std::ffi::OsString], out: PathBuf) -> anyhow::Result<Self> {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.args(args);
        Self::start_command(title, cmd, out)
    }

    fn start_command(title: String, mut cmd: Command, out: PathBuf) -> anyhow::Result<Self> {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn()?;
        let progress = Arc::new(Mutex::new(Progress::default()));
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let p = progress.clone();
        std::thread::spawn(move || {
            // (its log: the last error line, if it fails)
            let last_error = Arc::new(Mutex::new(String::new()));
            if let Some(err) = stderr {
                let last = last_error.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(err).lines().map_while(Result::ok) {
                        if line.contains("ERROR") || line.starts_with("Error") {
                            *last.lock().unwrap_or_else(|e| e.into_inner()) = line.split("] ").last().unwrap_or(&line).to_string();
                        }
                    }
                });
            }
            let mut done = false;
            if let Some(out) = stdout {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    let mut g = p.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(rest) = line.strip_prefix("PROGRESS ") {
                        let mut n = rest.split(' ').filter_map(|x| x.parse().ok());
                        (g.done, g.all) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
                    } else if line == "DONE" {
                        done = true;
                    }
                }
            }
            // (give its last log line a moment)
            std::thread::sleep(std::time::Duration::from_millis(200));
            let why = last_error.lock().unwrap_or_else(|e| e.into_inner()).clone();
            p.lock().unwrap_or_else(|e| e.into_inner()).finished = Some(if done {
                Ok(())
            } else if why.is_empty() {
                Err("the export stopped".into())
            } else {
                Err(why)
            });
        });
        Ok(Self { child: Some(child), progress, out, title, started: Instant::now() })
    }

    pub fn running(&self) -> bool {
        self.progress.lock().is_ok_and(|p| p.finished.is_none())
    }

    pub fn cancel(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_file(&self.out);
    }

    /// The panel at the top left (clear of the replay's controls): how far, how long left, Cancel; when done, where it is.
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<StatusAction> {
        let (done, all, finished) = {
            let p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
            (p.done, p.all, p.finished.clone())
        };
        let mut action = None;
        egui::Area::new(egui::Id::unique("video_export")).anchor(Align2::LEFT_TOP, [14.0, 14.0]).order(egui::Order::Foreground).show(ctx, |ui| {
            egui::Frame::new().fill(Color32::from_black_alpha(215)).corner_radius(10).inner_margin(12).show(ui, |ui| {
                ui.set_width(330.0);
                match &finished {
                    None => {
                        ui.label(RichText::new("Making the video").strong().color(Color32::WHITE));
                        ui.label(RichText::new(&self.title).small().color(Color32::GRAY));
                        let frac = if all > 0 { done as f32 / all as f32 } else { 0.0 };
                        let secs = self.started.elapsed().as_secs_f32();
                        let left = if done > 30 && frac > 0.0 { format!(" · about {} left", minutes((secs / frac - secs) as u64)) } else { String::new() };
                        ui.add(egui::ProgressBar::new(frac).text(format!("{:.0}%{left}", frac * 100.0)));
                        if ui.button("Cancel").clicked() {
                            action = Some(StatusAction::Cancel);
                        }
                    }
                    Some(Ok(())) => {
                        ui.label(RichText::new("Video saved").strong().color(Color32::from_rgb(120, 200, 120)));
                        ui.label(RichText::new(self.out.display().to_string()).small().color(Color32::LIGHT_GRAY));
                        ui.horizontal(|ui| {
                            if ui.button("Show in folder").clicked() {
                                action = Some(StatusAction::Show);
                            }
                            if ui.button("Close").clicked() {
                                action = Some(StatusAction::Close);
                            }
                        });
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new("The video was not made").strong().color(Color32::from_rgb(255, 150, 120)));
                        ui.label(RichText::new(e).small().color(Color32::LIGHT_GRAY));
                        if ui.button("Close").clicked() {
                            action = Some(StatusAction::Close);
                        }
                    }
                }
            });
        });
        action
    }

    /// The video in the system's file browser.
    pub fn show(&self) {
        let path = &self.out;
        #[cfg(target_os = "macos")]
        let r = Command::new("open").arg("-R").arg(path).spawn();
        #[cfg(windows)]
        let r = Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
        #[cfg(not(any(target_os = "macos", windows)))]
        let r = Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
        if let Err(e) = r {
            log::warn!("showing {}: {e}", path.display());
        }
    }
}

impl Drop for Export {
    fn drop(&mut self) {
        // (the game closing: an unfinished video is not left half made; a finished one's process is reaped)
        if self.running() {
            self.cancel();
        } else if let Some(mut c) = self.child.take() {
            let _ = c.wait();
        }
    }
}
