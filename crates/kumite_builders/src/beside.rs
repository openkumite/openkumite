//! Which files of a disc image's folder are the image's: all a builder is given of that folder, which may be the
//! player's Downloads. The rules are ok_converter_common's `disc`, which opens the image: a sheet (`.cue`, `.ccd`, `.mds`)
//! with the files it names, the sheet of an image, and the tracks of a split one.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;

/// Those of an image: a sheet reaches no other file.
const DISC: [&str; 15] = ["cue", "bin", "iso", "chd", "ccd", "img", "sub", "mds", "mdf", "ecm", "pbp", "wav", "raw", "dat", "cdda"];

fn ext(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// A name as a sheet may write it, without `.ecm`.
fn loose(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase().replace('_', " ");
    name.strip_suffix(".ecm").map(str::to_owned).unwrap_or(name)
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// The names a split image's other tracks have, `name` that of its first.
fn split(name: &str) -> BTreeSet<String> {
    let track = |n: u8| name.replace("track 1)", &format!("track {n})")).replace("track 01)", &format!("track {n:02})"));
    (2..=99).map(track).collect()
}

/// The files a `.cue` names.
fn named(cue: &Path) -> BTreeSet<String> {
    let mut text = Vec::new();
    let _ = std::fs::File::open(cue).and_then(|f| f.take(1 << 20).read_to_end(&mut text));
    let file = |line: &str| {
        let line = line.trim();
        let rest = line.get(..4).filter(|w| w.eq_ignore_ascii_case("FILE")).and(line.get(4..)).filter(|r| r.starts_with(char::is_whitespace))?.trim_start();
        let name = match rest.strip_prefix('"') {
            Some(r) => r.split('"').next(),
            None => rest.split_whitespace().next(),
        };
        name.map(loose)
    };
    String::from_utf8_lossy(&text).lines().filter_map(file).collect()
}

/// The names of the files in `dir` that belong to `chosen`, itself too.
pub fn of(dir: &Path, chosen: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::from([chosen.to_owned()]);
    let kind = ext(chosen);
    let all = || std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    // (a game's archives that make one set)
    if kind == "pk3" {
        out.extend(all().filter(|n| ext(n) == kind));
    }
    if !DISC.contains(&kind.as_str()) {
        return out;
    }
    let files: Vec<String> = all().filter(|n| DISC.contains(&ext(n).as_str())).collect();
    let me = loose(chosen);
    // its sheets: itself, or those of its name and the cues that name it
    let cues = files.iter().filter(|n| ext(n) == "cue" && (*n == chosen || kind != "cue"));
    let mut wanted = BTreeSet::new();
    for cue in cues {
        let names = named(&dir.join(cue));
        if cue == chosen || names.contains(&me) {
            out.insert(cue.clone());
            wanted.extend(names);
        }
    }
    let (whole, tracks) = (stem(&me), split(&me));
    for n in files {
        let other = loose(&n);
        // (an .mds may name an .mdf of another name)
        let same = stem(&other) == whole && ext(&n) != "cue";
        if wanted.contains(&other) || same || tracks.contains(&other) || (kind == "mds" && ext(&n) == "mdf") {
            out.insert(n);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // tests: a failure stops them
    use super::*;

    #[test]
    fn an_image_brings_its_own_files_and_no_other() {
        let dir = std::env::temp_dir().join(format!("kumite_beside_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let put = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        put("Two Tracks.cue", "FILE \"Two_Tracks_(Track 1).bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\nfile music.wav WAVE\r\nFILE \"../taxes.pdf\" BINARY\nFILE \"Coded.bin\" BINARY\n");
        for n in ["Two Tracks (Track 1).bin", "Music.WAV", "Coded.bin.ecm", "taxes.pdf", "taxes.zip", "notes.txt", "wallet.bin", "holiday.iso"] {
            put(n, "x");
        }
        for n in ["Clone.ccd", "Clone.img", "Clone.sub", "Alone (Track 01).bin", "Alone (Track 02).bin", "Alone.txt", "Al.mds", "Other.mdf", "pak0.pk3", "pak1.pk3"] {
            put(n, "x");
        }
        for n in ["Odd(Track 1) [v1].bin", "Odd(Track 2) [v1].bin", "Old.raw", "Old.cdda"] {
            put(n, "x");
        }
        put("Old.sheet.cue", "FILE Old.raw BINARY\nFILE Old.cdda BINARY");
        put("Bad.cue", "FILE \"taxes.pdf\" BINARY\nFILE \"notes.txt\" BINARY");
        let of = |chosen: &str| of(&dir, chosen).into_iter().collect::<Vec<_>>();
        let two = ["Coded.bin.ecm", "Music.WAV", "Two Tracks (Track 1).bin", "Two Tracks.cue"];
        // from the sheet, or from any file it names
        for chosen in ["Two Tracks.cue", "Two Tracks (Track 1).bin", "Coded.bin.ecm"] {
            assert_eq!(of(chosen), two, "{chosen}");
        }
        assert_eq!(of("Clone.ccd"), ["Clone.ccd", "Clone.img", "Clone.sub"]);
        assert_eq!(of("Clone.img"), ["Clone.ccd", "Clone.img", "Clone.sub"]);
        assert_eq!(of("Al.mds"), ["Al.mds", "Other.mdf"]);
        assert_eq!(of("Alone (Track 01).bin"), ["Alone (Track 01).bin", "Alone (Track 02).bin"]);
        assert_eq!(of("Odd(Track 1) [v1].bin"), ["Odd(Track 1) [v1].bin", "Odd(Track 2) [v1].bin"]);
        assert_eq!(of("Old.sheet.cue"), ["Old.cdda", "Old.raw", "Old.sheet.cue"]);
        assert_eq!(of("pak0.pk3"), ["pak0.pk3", "pak1.pk3"]);
        for alone in ["holiday.iso", "wallet.bin", "taxes.zip", "notes.txt", "Bad.cue"] {
            assert_eq!(of(alone), [alone]);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
