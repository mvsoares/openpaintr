//! Pins, before architecture plan item 6.1 lets layers share memory, that a
//! snapshot keeps its pixels while the editor goes on, and that undo and redo
//! restore every state around layers that were duplicated or left empty.

use std::io;

use openpaintr_core::{Document, Pixel};
use openpaintr_engine::{
    editor::{Editor, StrokeSpec},
    render_settings::AaMode,
    tolerance::{FillPattern, StrokeBlend},
};

const SIZE: (u32, u32) = (31, 23);

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(limit.max(1))) as u32
    }
}

type State = Vec<Vec<Pixel>>;

fn state(document: &Document) -> State {
    (0..document.layer_count())
        .map(|layer| document.layer_pixels(layer).expect("layer").to_vec())
        .collect()
}

fn stroke(editor: &mut Editor, random: &mut Random) {
    let color = Pixel([random.below(256) as u8, 90, 200, 255]);
    let spec = StrokeSpec::Paint {
        primary: color,
        secondary: color,
        pattern: FillPattern::Solid,
        blend: StrokeBlend::Normal,
        hardness: 100,
        spacing: 10,
        is_eraser: random.below(5) == 0,
    };
    editor.begin_stroke_with(spec, 1 + random.below(9), AaMode::Analytical);
    for _ in 0..1 + random.below(3) {
        editor.draw_to(Some((random.below(SIZE.0), random.below(SIZE.1))));
    }
    editor.finish_stroke();
}

#[test]
fn snapshots_and_history_stay_exact_around_shared_layers() -> io::Result<()> {
    for seed in 1..=30 {
        let mut random = Random(seed * 0x2545_f491);
        let mut editor = Editor::new(Document::new(SIZE.0, SIZE.1)?);
        // The state at each history position.
        let mut states = vec![state(&editor.document)];
        let mut snapshots: Vec<(Document, State)> = Vec::new();
        for step in 0..60 {
            if random.below(4) == 0 {
                let snapshot = editor.document.snapshot()?;
                let seen = state(&snapshot);
                assert_eq!(seen, state(&editor.document));
                snapshots.push((snapshot, seen));
            }
            let before = editor.undo_len();
            let layers = editor.document.layer_count();
            editor.selected = random.below(layers as u32) as usize;
            match random.below(7) {
                0 if layers < 8 => editor.add_layer()?,
                1 if layers < 8 => editor.duplicate_layer(editor.selected)?,
                2 if layers > 1 => editor.delete_layer(editor.selected)?,
                3 if editor.selected > 0 => editor.merge_layer_down(editor.selected)?,
                _ => stroke(&mut editor, &mut random),
            }
            if editor.undo_len() > before {
                states.truncate(before + 1);
                states.push(state(&editor.document));
            }
            // Walk back and forth, then continue from the newest state.
            if step % 11 == 10 {
                let newest = editor.undo_len();
                for position in (0..newest).rev() {
                    assert!(editor.undo()?);
                    assert_eq!(state(&editor.document), states[position], "seed {seed}");
                }
                for expected in &states[1..=newest] {
                    assert!(editor.redo()?);
                    assert_eq!(&state(&editor.document), expected, "seed {seed}");
                }
            }
        }
        for (snapshot, seen) in &snapshots {
            assert_eq!(&state(snapshot), seen, "seed {seed}");
        }
    }
    Ok(())
}
