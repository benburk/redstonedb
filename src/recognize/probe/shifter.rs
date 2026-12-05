//! Probing for a barrel shifter: its one output line A shifted, an input
//! line as wide its A, and every other lever a line of the shift, given
//! those roles and run through its test.

use super::{Fault, OneInputProbed, Role, Roles, lengths, try_roles};
use crate::interface::problem::Rule;
use crate::{category::Test, interface::inspect};

/// The barrel shifter the file in `data` is, from `report`'s levers and
/// outputs: its one output line, A shifted, an input line as wide its A,
/// and every other lever a line of the shift, its amount's signed with what
/// each is worth, as `1`, `2`, and `4`, given those roles and run through
/// its test. Or why it isn't one.
pub fn shifter(
    data: &[u8],
    report: &inspect::Report,
) -> Result<OneInputProbed, Fault> {
    let [out] = report.outputs.as_slice() else {
        return Err(Fault::Unfit(format!(
            "Outputs: expected 1 bus, found lines of {} bits",
            lengths(&report.outputs)
        )));
    };
    let width = out.bits.len();
    let mut why = Fault::Breaks(
        Rule::Buses,
        format!("A: expected {width} levers, found none"),
    );
    for a in report.inputs.iter().filter(|run| run.bits.len() == width) {
        let mut roles = Roles::default();
        roles.mark(
            Role::Control,
            report.inputs.iter().flat_map(|run| &run.bits),
        );
        roles.mark(Role::Operand(0), &a.bits);
        roles.mark(Role::Output(0), &out.bits);
        match try_roles(data, &roles, Test::BarrelShifter, false)? {
            Ok((file, run)) => {
                return Ok(OneInputProbed {
                    a: a.bits.clone(),
                    file,
                    run,
                });
            }
            Err(fault) => why = why.nearer(fault),
        }
    }
    Err(why)
}
