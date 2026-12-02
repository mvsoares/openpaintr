//! What the program answers today about how much history memory to use, from
//! the memory that Linux reports. The paths before it in the same fixture are
//! checked by the platform crate, which now gives them.

use std::{
    fs,
    path::{Path, PathBuf},
};

use openpaintr_platform::linux::mem_total;

use crate::history_budget;

const FIXTURE: &str = "tests/fixtures/platform/linux-answers.txt";
const SECTION: &str = "## history memory\n";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn the_history_budget_stays_the_same() -> std::io::Result<()> {
    let mut text = SECTION.to_owned();
    for meminfo in [
        "MemTotal:       16303428 kB\nMemFree:         1000000 kB\n",
        "MemFree: 1 kB\nMemTotal:  8388608 kB\n",
        "MemTotal: 1048576 kB\n",
        "MemTotal: 67108864 kB\n",
        "MemTotal: 2097151 kB\n",
        "MemTotal:\t3000000 kB\n",
        "",
        "MemTotal: many kB\n",
        "SwapTotal: 4 kB\n",
    ] {
        text.push_str(&format!(
            "{:?} -> {}\n",
            meminfo,
            history_budget::automatic(mem_total(meminfo))
        ));
    }
    let fixture = fs::read_to_string(root().join(FIXTURE))?;
    let (_, recorded) = fixture.split_once(SECTION).expect("the memory section");
    assert_eq!(text, format!("{SECTION}{recorded}"));
    Ok(())
}
