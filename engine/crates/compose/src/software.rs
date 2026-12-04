//! How long a grade the software adapter draws. The compiler of WARP (`d3d10warp.dll`, Windows'
//! adapter in software, what the engine draws with on a machine without a graphics card) fails at
//! a shader of a long grade, of FXC's code or of DXC's: the picture comes out black, clear or of
//! another colour, with no error (and the process may end, as seen before). So on the software
//! adapter with Direct3D 12 the compositor does not make the pipeline of a program of colour that
//! is longer than [`refusal`] allows ([`Compositor`](crate::Compositor)): the layer or the colour
//! of the frame is not drawn, with an error that says why ([`Refusal`]), and the card tells it to
//! those who listen ([`Gpu::when_refused`](crate::Gpu::when_refused)). A card draws every grade.
//!
//! The length of a program is measured in its correctors, as WARP compiles them: each corrector
//! once in a title, a colour or the timeline grade, twice in a picture of media (its shader does
//! the colour at two places), a qualifier and a Magic Mask or an effect lengthening it. In tenths
//! of a plain corrector:
//!
//! | compiler | plain | with a qualifier | with a Magic Mask or effect | most |
//! |---|---|---|---|---|
//! | FXC | 10 | 14 | 12 | 70 |
//! | DXC | 10 | 12 | 10 | 130 |
//!
//! What they are of: each case drawn on WARP 10.0.26100 in a process of its own, 3 times, in
//! release (`tests/software_grades.rs`, 2026-12-04), with FXC and with the DXC that the package
//! of the desktop brings, each corrector raising red by a hundredth, alone, with a Magic Mask or
//! with a qualifier. Every case came out the same in its 3 runs, right or wrong: the fault is of
//! the code compiled, not of chance. The most correctors drawn right, then the first drawn
//! wrong:
//!
//! | compiler | drawn by | plain | Magic Mask | qualifier |
//! |---|---|---|---|---|
//! | FXC | layer | 7, 8 | 6, 7 | 5, 6 |
//! | FXC | picture | 3, 4 | 3, 4 | 2, 3 |
//! | FXC | timeline | 7, 8 | 6, 7 | 5, 6 |
//! | DXC | layer | 13, 14 | 13, 14 | 11, 12 |
//! | DXC | picture | 6, 7 | 6, 7 | 5, 6 |
//! | DXC | timeline | 14, 15 | 13, 14 | 11, 12 |
//!
//! The lengths above place every case drawn wrong at or above 80 (FXC) or 140 (DXC), and every
//! case drawn right at or below 72 or 132 (but the timeline grade of 14 plain correctors, 140,
//! with DXC). The most allowed is one plain corrector less than the shortest drawn wrong. Windows, keys, blurs and LUTs were not measured, and count as plain: a
//! picture of three correctors, one qualified and two with windows and keys, 68 long, is drawn
//! right with FXC (`tests/support/windows_gpu.rs`).

use crate::{CompilerKind, Correctors, ShaderCompiler};

/// What draws a program of colour: the shaders differ in how often they do its function of
/// colour, which WARP compiles each time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// A title or a colour (`layer.wgsl`).
    Layer,
    /// A picture of media, or two of them mixed (`yuv.wgsl`, `between.wgsl`), which does it at
    /// two places.
    Picture,
    /// The timeline grade, or the output transform, over the canvas (`stage.wgsl`).
    Timeline,
}

impl Drawn {
    /// Its name, for a program to read.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Drawn::Layer => "layer",
            Drawn::Picture => "picture",
            Drawn::Timeline => "timeline",
        }
    }

    /// How many times its shader does the function of colour.
    fn places(self) -> usize {
        match self {
            Drawn::Layer | Drawn::Timeline => 1,
            Drawn::Picture => 2,
        }
    }
}

/// What compiles the shaders that WARP compiles again: it holds more of DXC's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compiler {
    /// FXC, and wgpu's choice (`auto`), which may be FXC.
    Fxc,
    /// DXC, as the package of the desktop brings it.
    Dxc,
}

impl Compiler {
    /// What compiles the shaders of `compiler`.
    #[must_use]
    pub fn of(compiler: &ShaderCompiler) -> Compiler {
        match compiler.kind {
            CompilerKind::Dxc(_) => Compiler::Dxc,
            CompilerKind::Fxc | CompilerKind::Auto => Compiler::Fxc,
        }
    }

    /// The lengths of its code, in tenths of a plain corrector: of a corrector, more of a
    /// qualifier, more of a Magic Mask or an effect, and the most that WARP draws (see the
    /// module).
    fn lengths(self) -> (usize, usize, usize, usize) {
        match self {
            Compiler::Fxc => (10, 4, 2, 70),
            Compiler::Dxc => (10, 2, 0, 130),
        }
    }
}

/// How long the code is that WARP compiles of `correctors` drawn by `drawn`, with the shaders of
/// `compiler`, in tenths of a plain corrector.
fn length(compiler: Compiler, drawn: Drawn, correctors: Correctors) -> usize {
    let (corrector, qualifier, models, _) = compiler.lengths();
    drawn.places()
        * (corrector * correctors.all
            + qualifier * correctors.qualified
            + models * correctors.with_models)
}

/// The most correctors such as `correctors` (as many of them with a qualifier, and with a Magic
/// Mask or an effect, in proportion) that the software adapter draws in a program of colour of
/// `drawn`, with the shaders of `compiler`. None where `correctors` has none.
#[must_use]
pub fn most(compiler: Compiler, drawn: Drawn, correctors: Correctors) -> usize {
    let long = length(compiler, drawn, correctors);
    if long == 0 {
        return usize::MAX;
    }
    compiler.lengths().3 * correctors.all / long
}

/// A program of colour that the software adapter does not draw: of `drawn`, of `correctors`
/// correctors, more than `most` such. `message` says so, and what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub drawn: Drawn,
    pub correctors: usize,
    pub most: usize,
    pub message: String,
}

/// What the message of every [`Refusal`] begins with.
pub const REFUSED: &str = "without a graphics card, a grade of more than ";

/// Whether `message`, an error of drawing, is that of a [`Refusal`]: the error of a frame, a
/// still or an export ends with the message of the refusal that it met.
#[must_use]
pub fn is_refusal(message: &str) -> bool {
    message.contains(REFUSED)
}

/// The refusal of a program of `correctors` drawn by `drawn`, where it is longer than the
/// software adapter draws with the shaders of `compiler`; none where it is not.
#[must_use]
pub fn refusal(compiler: Compiler, drawn: Drawn, correctors: Correctors) -> Option<Refusal> {
    if length(compiler, drawn, correctors) <= compiler.lengths().3 {
        return None;
    }
    // Longer than allowed is more correctors than the most such: all > most.
    let most = most(compiler, drawn, correctors);
    let of = match (correctors.qualified > 0, correctors.with_models > 0) {
        (false, false) => "",
        (true, false) => " such as these, with qualifiers,",
        (false, true) => " such as these, with Magic Masks or effects,",
        (true, true) => " such as these, with qualifiers, Magic Masks or effects,",
    };
    let whose = match drawn {
        Drawn::Timeline => "the timeline grade has",
        Drawn::Layer | Drawn::Picture => "the grade of the clip, with those of its group, has",
    };
    Some(Refusal {
        drawn,
        correctors: correctors.all,
        most,
        message: format!(
            "{REFUSED}{most} correctors{of} is not drawn, \
             and {whose} {}: the software adapter would draw it wrong or end the engine. It is \
             drawn on a graphics card, or with fewer correctors",
            correctors.all
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn correctors(all: usize, qualified: usize, with_models: usize) -> Correctors {
        Correctors {
            all,
            qualified,
            with_models,
        }
    }

    fn every() -> impl Iterator<Item = (Compiler, Drawn)> {
        [Compiler::Fxc, Compiler::Dxc]
            .into_iter()
            .flat_map(|compiler| {
                [Drawn::Layer, Drawn::Picture, Drawn::Timeline]
                    .into_iter()
                    .map(move |drawn| (compiler, drawn))
            })
    }

    #[test]
    fn a_grade_up_to_the_bound_is_drawn_and_one_beyond_it_is_refused_with_why() {
        for (compiler, drawn) in every() {
            for (qualified, with_models) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let each = |all| correctors(all, all * qualified, all * with_models);
                let most = most(compiler, drawn, each(1));
                assert!(most >= 1, "{compiler:?} {drawn:?}");
                assert_eq!(refusal(compiler, drawn, each(most)), None);
                let refused = refusal(compiler, drawn, each(most + 1)).unwrap();
                assert_eq!((refused.correctors, refused.most), (most + 1, most));
                assert!(refused.message.contains("without a graphics card"));
                assert!(refused.message.contains(&format!("has {}", most + 1)));
                // Known as a refusal, as the frame's error that ends with it.
                assert!(is_refusal(&format!(
                    "layer 0 cannot be drawn: {}",
                    refused.message
                )));
            }
        }
        // Other errors of drawing are not.
        assert!(!is_refusal("the card was lost"));
        assert!(!is_refusal(
            "layer 0 cannot be drawn: the pipeline could not be made"
        ));
    }

    #[test]
    fn the_bounds_are_those_measured() {
        // Each the most drawn right in the measurement (see the module), or fewer.
        let bound = |compiler, drawn, qualified, with_models| {
            most(compiler, drawn, correctors(1, qualified, with_models))
        };
        for drawn in [Drawn::Layer, Drawn::Timeline] {
            assert_eq!(bound(Compiler::Fxc, drawn, 0, 0), 7);
            assert_eq!(bound(Compiler::Fxc, drawn, 0, 1), 5);
            assert_eq!(bound(Compiler::Fxc, drawn, 1, 0), 5);
            assert_eq!(bound(Compiler::Dxc, drawn, 0, 0), 13);
            assert_eq!(bound(Compiler::Dxc, drawn, 0, 1), 13);
            assert_eq!(bound(Compiler::Dxc, drawn, 1, 0), 10);
        }
        assert_eq!(bound(Compiler::Fxc, Drawn::Picture, 0, 0), 3);
        assert_eq!(bound(Compiler::Fxc, Drawn::Picture, 0, 1), 2);
        assert_eq!(bound(Compiler::Fxc, Drawn::Picture, 1, 0), 2);
        assert_eq!(bound(Compiler::Dxc, Drawn::Picture, 0, 0), 6);
        assert_eq!(bound(Compiler::Dxc, Drawn::Picture, 0, 1), 6);
        assert_eq!(bound(Compiler::Dxc, Drawn::Picture, 1, 0), 5);
        // A picture of three correctors, one with a qualifier, as `windows_gpu.rs` draws.
        assert_eq!(
            refusal(Compiler::Fxc, Drawn::Picture, correctors(3, 1, 0)),
            None
        );
    }

    #[test]
    fn the_correctors_of_the_grades_of_a_layer_are_counted_in_its_program() {
        use columbina_model::grade::ai::MagicMask;
        use columbina_model::grade::{Grade, Link, Node, NodeKind, Qualifier};

        use crate::grade::{GradeOptions, NoLuts, Prepared};
        use crate::Stage;

        // A corrector, one with a Magic Mask, one disabled, which is a pass, and one with a
        // qualifier.
        let mut nodes = vec![
            Node::corrector("a"),
            Node::corrector("b"),
            Node::corrector("c"),
            Node::corrector("d"),
        ];
        if let NodeKind::Corrector(corrector) = &mut nodes[1].kind {
            corrector.magic_mask = Some(MagicMask::default());
        }
        nodes[2].enabled = false;
        if let NodeKind::Corrector(corrector) = &mut nodes[3].kind {
            corrector.qualifier = Some(Qualifier::default());
        }
        let mut grade = Grade {
            nodes,
            links: vec![
                Link::rgb("source", "a"),
                Link::rgb("a", "b"),
                Link::rgb("b", "c"),
                Link::rgb("c", "d"),
                Link::rgb("d", "output"),
            ],
        };
        grade.sort_links();
        let ops: Vec<_> = Prepared::new(&grade, &GradeOptions::default(), &NoLuts)
            .ops_at(0.0)
            .collect();
        assert_eq!(ops.last().unwrap().correctors, correctors(3, 1, 1));
        // Those before it, the libraries, have none.
        assert!(ops[..ops.len() - 1]
            .iter()
            .all(|op| op.correctors == Correctors::default()));
        // The grades of a clip and of its group, one after another, in one program.
        let twice = Stage {
            ops: ops.iter().chain(&ops).cloned().collect(),
        };
        let (program, _) = crate::color::program(&[&twice]).unwrap();
        assert_eq!(program.correctors, correctors(6, 2, 2));
    }

    #[test]
    fn a_grade_without_correctors_is_never_refused() {
        for (compiler, drawn) in every() {
            assert_eq!(refusal(compiler, drawn, Correctors::default()), None);
        }
    }
}
