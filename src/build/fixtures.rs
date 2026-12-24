//! Builds for unit tests to start from.

use super::{
    Build, Credits, Encoding, Entry, File, Operands, Orientation, Specs,
    Status, Visibility,
    tag::{self, Tag},
};
use crate::category::Flag;

/// A build of `category` with nothing but its orientation and `tags`.
pub(crate) fn schematic(
    category: &str,
    orientation: Orientation,
    tags: &[&str],
) -> Build {
    Build {
        id: String::new(),
        category: category.to_owned(),
        name: None,
        specs: Specs {
            width: Some(8),
            orientation,
            encoding: Some(Encoding::Binary),
            ..Specs::default()
        },
        file: File {
            size: (1, 1, 1),
            conventional: true,
            ..File::default()
        },
        entry: Entry {
            visibility: Visibility::Public,
            ..Entry::default()
        },
        stacking: Vec::new(),
        widened: Vec::new(),
        stacked_from: None,
        credits: Credits {
            authors: vec!["embizone".to_owned()],
            ..Credits::default()
        },
        built_on: None,
        flags: Vec::new(),
        description: None,
        unverified: None,
        status: Status::default(),
        operands: Operands::Split,
        unaligned: false,
        tags: tags
            .iter()
            .map(|name| Tag {
                name: (*name).to_owned(),
                token: None,
                kind: tag::Kind::Other,
            })
            .collect(),
    }
}

/// A horizontal adder of `design`, with the flags named `flags`, and
/// `tags`.
pub(crate) fn adder(
    design: Option<&str>,
    flags: &[&'static str],
    tags: &[&str],
) -> Build {
    let mut s = schematic("adder", Orientation::Horizontal, tags);
    s.specs.design = design.map(str::to_owned);
    s.flags = flags
        .iter()
        .map(|&name| Flag { name, label: name })
        .collect();
    s
}
