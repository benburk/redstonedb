//! Which of two interchangeable operands is A.

use crate::schem::{
    Pos,
    lines::{Role, Roles},
};

/// Which of two operands probing finds interchangeable, as an adder's or a
/// gate's, whose test passes either way round, is A: the one its author
/// coloured A, lime, rather than B, light blue, as
/// [`crate::recognize::colours::operand_marks`] reads the colours of its
/// levers' blocks, `marked`; else, where the colours name neither or both,
/// the one holding the least place, west first, then down, then north, as
/// [`Pos`] orders them. An operand the test passes only one way round is
/// that way whatever its colour. Every build is read so, uploaded or kept.
#[derive(Clone, Copy, Default)]
pub struct Order<'r> {
    pub marked: Option<&'r Roles>,
}

impl<'r> Order<'r> {
    /// The order the colours `marked` give, as
    /// [`crate::recognize::colours::operand_marks`] reads them.
    pub fn coloured(marked: &'r Roles) -> Self {
        Order {
            marked: Some(marked),
        }
    }
}

impl Order<'_> {
    /// Whether `a` and `b` are A and B in that order rather than the other
    /// way round.
    pub fn keeps(&self, a: &[Pos], b: &[Pos]) -> bool {
        let named = |bits: &[Pos], n: u8| {
            self.marked.map_or(0, |marked| {
                bits.iter()
                    .filter(|&&pos| marked.get(pos) == Some(Role::Operand(n)))
                    .count()
            })
        };
        let kept = named(a, 0) + named(b, 1);
        let swapped = named(a, 1) + named(b, 0);
        if kept != swapped {
            return kept > swapped;
        }
        a.iter().min() <= b.iter().min()
    }

    /// `a` and `b` as A and B, in the order [`Order::keeps`] prefers.
    pub fn of<T: AsRef<[Pos]>>(&self, a: T, b: T) -> (T, T) {
        if self.keeps(a.as_ref(), b.as_ref()) {
            (a, b)
        } else {
            (b, a)
        }
    }
}
