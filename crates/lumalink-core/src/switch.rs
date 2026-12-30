// SPDX-FileCopyrightText: 2026 keepvaibin
// SPDX-License-Identifier: GPL-3.0-only
//! `lumalink switch`: the HD textures and cutscenes of the player's own copy of the Switch version as one .luma
//! (docs/modding/get-started/hd-cutscenes-and-switch-assets.md). Nebula's own importer (nebula_import::switch_assets)
//! finds and names the textures; ffmpeg turns the cutscenes (VP9) into AV1, which LumaLink packs as Nebula's .nmov, the
//! form that plays on every system. The disc's sound and subtitles stay: a video at MovieData/<movie> replaces the picture.

use crate::jobs::{self, Inputs, PackOutcome};
use crate::say;
use anyhow::{anyhow, bail, Context, Result};
use luma_validate::Report;
use nebula_import::cook::{movie_cook, refuse};
use nebula_import::switch_assets::{Dump, Report as Textures};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The mod's id, the folder name Nebula's own import gives it, so one replaces the other.
pub const ID: &str = "switch-hd";
/// The first Nebula release that takes a video at a movie's path in a .luma.
pub const NEBULA: &str = "2.0.3";

/// The game's movies the Switch version has a video for, each the name of a file in MovieData.
const NAMES: [&str; 9] = ["EndingA", "EndingALuigi", "EndingB", "EpilogueA", "EpilogueALuigi", "FinalBattle", "FinalBattleLuigi", "PrologueA", "PrologueB"];

/// The videos the mod gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Movies {
    None,
    /// The dump's own .webm files: Nebula plays them on Windows only.
    Windows,
    /// Made into .nmov with this ffmpeg.
    Every(PathBuf),
}

pub struct Made {
    pub report: Report,
    pub outcome: PackOutcome,
    pub textures: Textures,
    pub movies: usize,
}

/// Runs `program` without a window and with nothing to read.
fn quiet(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

/// The ffmpeg on the PATH (or `given`), when it runs and has the AV1 encoder.
pub fn find_ffmpeg(given: Option<&Path>) -> Option<PathBuf> {
    let program = given.unwrap_or(Path::new("ffmpeg"));
    let out = quiet(program).args(["-hide_banner", "-encoders"]).stderr(Stdio::null()).output().ok()?;
    (out.status.success() && String::from_utf8_lossy(&out.stdout).contains("libsvtav1")).then(|| program.to_path_buf())
}

/// The one line that installs ffmpeg on this system.
pub fn ffmpeg_hint() -> &'static str {
    if cfg!(windows) {
        "winget install Gyan.FFmpeg"
    } else if cfg!(target_os = "macos") {
        "brew install ffmpeg"
    } else {
        "sudo apt install ffmpeg"
    }
}

/// The Switch cutscenes are BT.709 at video range and do not say so: tagged, not converted.
const TAGS: &str = "setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709";

/// About twice the size of the Switch version's own video with no loss an eye finds (VMAF 98 of the ending, 6 s), and quick to
/// decode on a phone.
fn encode_args(from: &Path, to: &Path) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = ["-nostdin", "-v", "error", "-y", "-i"].iter().map(Into::into).collect();
    args.push(from.into());
    args.extend(["-map", "0:v:0", "-vf", TAGS, "-c:v", "libsvtav1", "-crf", "30", "-preset", "6", "-g", "120", "-svtav1-params", "tune=0:fast-decode=1", "-pix_fmt", "yuv420p", "-an", "-f", "webm"].iter().map(Into::into));
    args.push(to.into());
    args
}

/// One cutscene as a .nmov in `folder`.
fn movie(ffmpeg: &Path, from: &Path, folder: &Path) -> Result<()> {
    let name = from.file_stem().unwrap_or(OsStr::new("movie")).to_string_lossy().into_owned();
    let av1 = crate::files::Part::at(folder.join(format!("{name}.av1.webm")));
    let out = quiet(ffmpeg).args(encode_args(from, av1.path())).output().with_context(|| say!("LumaLink.Switch.FfmpegFailed", name = name, why = ffmpeg.display()))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        bail!(say!("LumaLink.Switch.FfmpegFailed", name = name, why = said.lines().last().unwrap_or_default()));
    }
    let bytes = std::fs::read(av1.path()).with_context(|| say!("LumaLink.CannotRead", path = av1.path().display()))?;
    let (nmov, _) = movie_cook::cook_file(&format!("{name}.webm"), bytes, None).map_err(|error| match refuse::refusal_of(&error) {
        Some(finding) => anyhow!(luma_validate::reason(finding, crate::text::language())),
        None => error,
    })?;
    let to = folder.join(format!("{name}.nmov"));
    std::fs::write(&to, nmov).with_context(|| say!("LumaLink.CannotWrite", path = to.display()))
}

fn manifest() -> String {
    let fields: [(&str, serde_json::Value); 9] = [
        ("format", "1.1".into()),
        ("id", ID.into()),
        ("version", "1.0.0".into()),
        ("name", "Switch HD".into()),
        ("summary", "HD textures and cutscenes from your own copy of the Switch version, for personal use only.".into()),
        ("authors", serde_json::json!(["Personal copy"])),
        ("game", serde_json::json!({ "id": "RMG", "regions": luma_validate::REGIONS })),
        ("nebula", format!(">={NEBULA}").into()),
        ("layers", serde_json::json!([{ "name": "base" }])),
    ];
    let lines: Vec<String> = fields.iter().map(|(k, v)| format!("  \"{k}\": {v}")).collect();
    format!("{{\n{}\n}}\n", lines.join(",\n"))
}

/// The dump at `from` as the .luma `output`, checked as `pack` checks one. `step` is told of each part as it begins.
pub fn make(from: &Path, output: &Path, movies: &Movies, inputs: &Inputs, step: &mut dyn FnMut(String)) -> Result<Made> {
    if output.exists() {
        bail!(say!("LumaLink.AlreadyThere", path = output.display()));
    }
    let dump = Dump::open(from).map_err(|e| match nebula_import::switch_assets::data_folder(from) {
        None => anyhow!(say!("LumaLink.Switch.NoDump", path = from.display())),
        Some(_) => e,
    })?;
    // Beside the .luma: a system's temporary folder can be too small for the files, and a move from there a copy.
    let place = output.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let work = tempfile::Builder::new().prefix(".lumalink-switch-").tempdir_in(place).with_context(|| say!("LumaLink.CannotMake", path = place.display()))?;
    let folder = work.path().join(ID);
    let base = folder.join("layers").join("base");
    std::fs::create_dir_all(&base)?;
    std::fs::write(folder.join("luma.json"), manifest())?;
    step(say!("LumaLink.Switch.Textures"));
    let textures = dump.textures(&base.join("textures"), &mut |_| true)?;
    let mut made = 0;
    let videos: Vec<&PathBuf> = dump.movies.iter().filter(|f| f.file_stem().and_then(OsStr::to_str).is_some_and(|n| NAMES.contains(&n))).collect();
    if *movies != Movies::None && !videos.is_empty() {
        let into = base.join("files").join("MovieData");
        std::fs::create_dir_all(&into)?;
        for (i, file) in videos.iter().enumerate() {
            let name = file.file_name().unwrap_or_default();
            match movies {
                Movies::Every(ffmpeg) => {
                    step(say!("LumaLink.Switch.Movie", name = name.to_string_lossy(), number = i + 1, of = videos.len()));
                    movie(ffmpeg, file, &into)?;
                }
                _ => {
                    std::fs::copy(file, into.join(name)).with_context(|| say!("LumaLink.CannotRead", path = file.display()))?;
                }
            }
            made += 1;
        }
    }
    if textures.matched == 0 && made == 0 {
        bail!(say!("LumaLink.Switch.NoDump", path = from.display()));
    }
    step(say!("LumaLink.Switch.Packing"));
    // Its game paths are the movies named above, which every release has, so it needs no game to check them against,
    // and it is for the release that plays it, whichever one is installed here.
    let inputs = Inputs { nebula: Some(NEBULA.into()), ..inputs.clone() };
    let (report, outcome) = jobs::pack_made(&folder, Some(output.to_path_buf()), &inputs, |_| false)?;
    Ok(Made { report, outcome, textures, movies: made })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up dump: one picture on demand that the table has, one cutscene.
    fn dump(root: &Path) -> PathBuf {
        let data = root.join("romfs/data");
        let row = include_str!("../../../nebula/crates/nebula-import/data/switch_textures.tsv").lines().find(|l| !l.starts_with('#') && l.ends_with("\t0")).unwrap();
        let key = u64::from_str_radix(row.split('\t').next().unwrap(), 16).unwrap();
        for f in ["texture_replace", "ondemand_texture_replace/MarioGalaxy", "video_replace/MarioGalaxy/MovieData"] {
            std::fs::create_dir_all(data.join(f)).unwrap();
        }
        std::fs::write(data.join("texture_replace/MarioGalaxy.hix"), b"HIDX\0\0\0\0").unwrap();
        std::fs::write(data.join("texture_replace/MarioGalaxy.har"), b"HARC\0\0\0\0\0\0\0\0").unwrap();
        // The smallest PNG: 1 x 1, one gray value.
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0\x3a\x7e\x9b\x55\0\0\0\x0aIDATx\x9cch\0\0\0\x82\0\x81w\xcdr\xb6\0\0\0\0IEND\xaeB`\x82";
        std::fs::write(data.join(format!("ondemand_texture_replace/MarioGalaxy/{key}.png")), png).unwrap();
        std::fs::write(data.join("video_replace/MarioGalaxy/MovieData/PrologueA.webm"), b"video").unwrap();
        std::fs::write(data.join("video_replace/MarioGalaxy/MovieData/Other.webm"), b"video").unwrap();
        root.join("romfs")
    }

    #[test]
    fn a_dump_becomes_one_luma_for_the_release_that_plays_it() {
        let dir = tempfile::tempdir().unwrap();
        let (from, out) = (dump(dir.path()), dir.path().join("switch-hd.luma"));
        let mut steps = 0;
        let made = make(&from, &out, &Movies::Windows, &Inputs::none(), &mut |_| steps += 1).unwrap();
        assert!(made.report.passed(), "{:?}", made.report.findings);
        assert_eq!((made.textures.matched, made.movies, steps), (1, 1, 2));
        let names: Vec<String> = crate::luma_file::list(&out).unwrap().into_iter().map(|e| e.name).collect();
        assert!(names.contains(&"layers/base/files/MovieData/PrologueA.webm".into()) && !names.iter().any(|n| n.contains("Other")), "{names:?}");
        let out = dir.path().join("textures.luma");
        let made = make(&from, &out, &Movies::None, &Inputs::none(), &mut |_| ()).unwrap();
        assert!(matches!(made.outcome, PackOutcome::Packed { .. }) && made.movies == 0);
        let names: Vec<String> = crate::luma_file::list(&out).unwrap().into_iter().map(|e| e.name).collect();
        assert!(names.iter().any(|n| n.starts_with("layers/base/textures/tex1_")), "{names:?}");
        assert!(String::from_utf8(crate::luma_file::read_entry(&out, "luma.json").unwrap()).unwrap().contains(&format!(">={NEBULA}")));
        // Never over a file that is there, and nothing left beside it.
        assert!(make(&from, &out, &Movies::None, &Inputs::none(), &mut |_| ()).is_err());
        assert!(std::fs::read_dir(dir.path()).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".lumalink")));
        let other = tempfile::tempdir().unwrap();
        assert!(make(other.path(), &dir.path().join("b.luma"), &Movies::None, &Inputs::none(), &mut |_| ()).is_err());
    }

    #[test]
    fn an_ffmpeg_that_is_not_there_or_fails_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-ffmpeg");
        assert_eq!(find_ffmpeg(Some(&missing)), None);
        let error = make(&dump(dir.path()), &dir.path().join("a.luma"), &Movies::Every(missing), &Inputs::none(), &mut |_| ()).err().unwrap();
        assert!(format!("{error:#}").contains("PrologueA") && !dir.path().join("a.luma").exists());
    }
}
