use app::{
    category::Test, interface, recognize::probe::recognize_as, schem::Blocks,
    simulate::Report, standard::standardize,
};

#[test]
fn a_strength_sign_preserves_a_binary_comparator_bus() {
    for (fixture, strength, wrong) in [
        (
            include_bytes!("fixtures/signal-strength/incrementer-1ss.schem")
                .as_slice(),
            1,
            0,
        ),
        (
            include_bytes!("fixtures/signal-strength/incrementer-2ss.schem")
                .as_slice(),
            2,
            64,
        ),
    ] {
        let data = standardize::standardize(fixture).unwrap();
        let recognized = recognize_as(&data, Some("incrementer")).unwrap();
        assert_eq!(recognized.found.is_some(), wrong == 0);
        let blocks = Blocks::read(&recognized.file).unwrap();
        let inputs = interface::read(&blocks).inputs;
        let a = inputs.iter().find(|input| input.a()).unwrap();
        assert_eq!(a.on_strength, Some(strength));
        assert_eq!(a.bits.len(), 8);
        assert!(!a.signal_strength);
        let Report::Ran(run) = Test::Incrementer.run(&blocks) else {
            panic!("A fixed-strength binary incrementer should be testable");
        };
        assert_eq!((run.cases, run.wrong), (512, wrong));
    }
}

#[test]
fn a_comparator_input_sign_must_face_the_input() {
    let fixture =
        include_bytes!("fixtures/signal-strength/incrementer-front-sign.schem");
    let blocks = Blocks::read(fixture).unwrap();
    let found = interface::inspect::inspect(&blocks);
    assert_eq!(found.digits[0].bits.len(), 8);
    assert_eq!(found.inputs[0].bits.len(), 1);
}

#[test]
fn conflicting_on_strengths_are_reported_on_their_signs() {
    let fixture = include_bytes!(
        "fixtures/signal-strength/incrementer-conflicting.schem"
    );
    let blocks = Blocks::read(fixture).unwrap();
    let found = interface::inspect::inspect(&blocks);
    let problem = found
        .errors
        .iter()
        .find(|p| p.rule == interface::problem::Rule::ConflictingInputStrength)
        .unwrap();
    assert!(problem.message.contains("1ss and 3ss"));
    assert_eq!(problem.at, [[3, 0, 4], [3, 2, 4]]);
}

#[tokio::test]
async fn publishing_keeps_the_strength_sign_and_logical_width() {
    use app::{
        category::Category,
        ingest::{
            prepare::Upload,
            publish::{self, Kept},
        },
    };
    let fixture =
        include_bytes!("fixtures/signal-strength/incrementer-1ss.schem");
    let upload = Upload::read(fixture).unwrap();
    let kept = publish::kept(&Category::all(), "incrementer", &upload)
        .await
        .unwrap()
        .unwrap();
    let Kept::Standard(file) = kept else {
        panic!("The 1ss incrementer should publish as a verified incrementer");
    };
    let Report::Ran(run) = Test::Incrementer.run(&file.blocks) else {
        panic!("The saved incrementer should be testable");
    };
    assert_eq!((run.cases, run.wrong), (512, 0));
}

#[test]
fn changing_only_the_input_strength_invalidates_simulation_results() {
    let key = |data: &[u8]| {
        app::recognize::roles::circuit_key(data, &[], app::stack::Buses::own())
            .unwrap()
    };
    assert_ne!(
        key(include_bytes!(
            "fixtures/signal-strength/incrementer-1ss.schem"
        )),
        key(include_bytes!(
            "fixtures/signal-strength/incrementer-2ss.schem"
        ))
    );
}

#[tokio::test]
async fn an_alu_control_keeps_its_operations_and_exact_on_strength() {
    use app::{
        category::Category,
        ingest::{prepare::Upload, publish},
    };
    // The AND/OR/XOR selector of alu-8-and-xor is driven through
    // a comparator. Its sign also declares the on strength.
    let data = include_bytes!("fixtures/signal-strength/alu-3ss.schem");
    let recognized = recognize_as(data, None).unwrap();
    let upload = Upload::read(&recognized.file).unwrap();
    let publish::Kept::Standard(file) =
        publish::kept(&Category::all(), "alu", &upload)
            .await
            .unwrap()
            .unwrap()
    else {
        panic!("expected a verified ALU")
    };
    let ports = interface::read(&file.blocks);
    let selector = ports
        .inputs
        .iter()
        .find(|p| p.on_strength == Some(3))
        .unwrap();
    assert!(selector.control());
    assert_eq!(selector.bits.len(), 1);
    assert_eq!(selector.name, "and or xor");
    assert_eq!(selector.words, ["and", "or", "xor"]);
    let Report::Ran(run) = Test::Alu.run(&file.blocks) else {
        panic!("expected a testable ALU")
    };
    assert_eq!((run.cases, run.wrong), (6144, 0));
}
