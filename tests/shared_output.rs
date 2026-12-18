use app::{
    category::{Category, Test},
    ingest::{prepare::Upload, publish},
    interface::{self, Kept},
    recognize::probe,
    schem::{Blocks, lines},
    simulate::{Circuit, Report},
};
use std::sync::atomic::AtomicBool;

#[tokio::test]
async fn a_lever_on_an_output_keeps_both_buses_and_counts_the_repeater() {
    let data = include_bytes!("fixtures/shared-lever-incrementer.schem");
    let raw = Blocks::read(data).unwrap();
    let reading = interface::read(&raw);
    assert_eq!(reading.outputs[0].bits.len(), 8);
    let recognized = probe::recognize(data).unwrap();
    assert!(recognized.found.is_some(), "{:?}", recognized.problems);
    let upload = Upload::read(&recognized.file).unwrap();
    let publish::Kept::Standard(prepared) =
        publish::kept(&Category::all(), "incrementer", &upload)
            .await
            .unwrap()
            .unwrap()
    else {
        panic!("expected a verified incrementer");
    };
    let kept = Kept::read(&prepared.blocks).unwrap();
    let restored =
        lines::with(&prepared.stored().unwrap(), Some(&kept.roles())).unwrap();
    let blocks = Blocks::read(&restored).unwrap();
    let ports = interface::read(&blocks);
    assert_eq!(ports.inputs.len(), 1);
    assert_eq!(ports.inputs[0].bits.len(), 8);
    assert_eq!(ports.outputs[0].bits.len(), 8);
    let Report::Ran(run) = Test::Incrementer.run(&blocks) else {
        panic!("expected a testable incrementer")
    };
    assert_eq!((run.cases, run.wrong), (256, 0));
    let timing = Test::Incrementer
        .time(&blocks, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(timing.outputs[0].latency, 3);
    assert!(timing.synced);
    assert_eq!(timing.outputs[0].carried, 0);
    assert_eq!(Circuit::new(&blocks, &ports).unwrap().carried().port(0), 0);
}

#[test]
fn only_a_lever_attached_to_the_support_counts_as_using_it() {
    for (facing, expected) in [("south", 0), ("north", 3)] {
        // The lever either hangs from the output support or from the
        // block opposite it. Both placements put it beside the output.
        let mut states = std::collections::HashMap::new();
        for pos in [[1, 0, 1], [1, 0, 3], [0, 1, 1]] {
            states.insert(pos, "minecraft:stone".to_owned());
        }
        states.insert(
            [1, 0, 2],
            format!("minecraft:lever[face=wall,facing={facing},powered=false]"),
        );
        states.insert([1,1,1],"minecraft:repeater[delay=3,facing=west,locked=false,powered=false]".to_owned());
        let blocks = Blocks::from_grid([3, 2, 4], &states);
        let ports = interface::read(&blocks);
        assert_eq!(ports.outputs.len(), 1);
        let circuit = Circuit::new(&blocks, &ports).unwrap();
        assert_eq!(circuit.carried().bit(0, 0), expected);
    }
}
