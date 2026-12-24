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

/// `fixture` with each sign's strength taken off it, and the sign too when
/// it says nothing else, as an author who signs none uploads it.
fn unsigned(fixture: &[u8]) -> Vec<u8> {
    let blocks = Blocks::read(fixture).unwrap();
    let mut gone = std::collections::BTreeMap::new();
    let mut kept = std::collections::BTreeMap::new();
    for (&pos, lines) in &blocks.signs {
        let rest: Vec<String> = lines
            .iter()
            .filter(|line| !line.is_empty() && !line.ends_with("ss"))
            .cloned()
            .collect();
        if rest.is_empty() {
            gone.insert(pos, "minecraft:air".to_owned());
        } else {
            let facing =
                app::schem::Direction::facing(blocks.get(pos)).unwrap();
            kept.insert(pos, (facing, rest));
        }
    }
    let blocks = blocks.with_wall_signs(&kept).unwrap();
    let blocks = blocks.edited(&gone).unwrap();
    assert!(blocks.signs.values().flatten().all(|l| !l.ends_with("ss")));
    blocks.encode().unwrap()
}

/// The strength each of `blocks`' signs gives, those giving none left out.
fn strengths_signed(blocks: &Blocks) -> Vec<&str> {
    blocks
        .signs
        .values()
        .flatten()
        .map(String::as_str)
        .filter(|line| line.ends_with("ss"))
        .collect()
}

/// No sign says a comparator input takes a bit: no hex category fits, so
/// each strength is tried, and the one that works is signed, once for each
/// line, a bus of 8 or A and B side by side.
#[test]
fn an_unsigned_binary_comparator_input_is_recognized_at_its_strength() {
    for (fixture, found, test, strength, signs) in [
        (
            include_bytes!("fixtures/rca-1-strength-inputs.schem").as_slice(),
            "an adder: all 8 cases right, A + B + carry in",
            Test::Adder,
            3,
            2,
        ),
        (
            include_bytes!("fixtures/signal-strength/incrementer-1ss.schem"),
            "an incrementer: all 512 cases right, A + increment",
            Test::Incrementer,
            1,
            1,
        ),
    ] {
        let recognized = recognize_as(&unsigned(fixture), None).unwrap();
        assert_eq!(recognized.found.as_deref(), Some(found));
        let blocks = Blocks::read(&recognized.file).unwrap();
        let signed = format!("{strength}ss");
        assert_eq!(strengths_signed(&blocks), vec![signed.as_str(); signs]);
        for port in interface::read(&blocks).inputs {
            assert!(!port.signal_strength);
            assert!(port.control() || port.on_strength == Some(strength));
        }
        let Report::Ran(run) = test.run(&blocks) else {
            panic!("a recognized build is testable");
        };
        assert_eq!((run.wrong, run.on_strengths), (0, vec![strength]));
    }
}

/// A comparator selecting an ALU's operations has them on its sign, which
/// keeps them and gains the strength.
#[test]
fn a_strength_found_joins_what_a_sign_already_says() {
    let fixture = include_bytes!("fixtures/signal-strength/alu-3ss.schem");
    let recognized = recognize_as(&unsigned(fixture), None).unwrap();
    assert!(recognized.found.is_some(), "{:?}", recognized.problems);
    let blocks = Blocks::read(&recognized.file).unwrap();
    let ports = interface::read(&blocks);
    let selector = ports
        .inputs
        .iter()
        .find(|p| p.on_strength.is_some())
        .unwrap();
    assert_eq!(selector.words, ["and", "or", "xor"]);
}

/// A build of hex digits gone wrong stays one, though with bits it does
/// something plainer: this adder drops some carries, so it takes the OR of
/// bits at 7. Nor is one meant as a hex adder ever read as bits.
#[test]
fn a_broken_hex_build_is_not_read_as_bits() {
    let broken = include_bytes!("fixtures/hex-adder-64.schem");
    let recognized = recognize_as(broken, None).unwrap();
    assert_eq!(recognized.found, None);
    let adder = include_bytes!("fixtures/rca-1-strength-inputs.schem");
    let meant = recognize_as(&unsigned(adder), Some("hex_adder")).unwrap();
    assert_eq!(meant.found, None);
    let meant = recognize_as(&unsigned(adder), Some("adder")).unwrap();
    assert!(meant.found.is_some());
}

/// Signs are written as each release keeps them, and read back the same.
#[test]
fn a_strength_sign_is_written_for_every_release() {
    let fixture = include_bytes!("fixtures/rca-1-strength-inputs.schem");
    for version in [2975, 3465, 4440] {
        let mut nbt = app::schem::decode(fixture).unwrap();
        nbt.body
            .insert("DataVersion".to_owned(), fastnbt::Value::Int(version));
        let blocks = Blocks::of(nbt).unwrap();
        let signs = blocks
            .signs
            .keys()
            .map(|&pos| {
                let facing =
                    app::schem::Direction::facing(blocks.get(pos)).unwrap();
                (pos, (facing, vec!["12ss".to_owned()]))
            })
            .collect();
        let written = blocks.with_wall_signs(&signs).unwrap();
        let read = Blocks::read(&written.encode().unwrap()).unwrap();
        assert_eq!(strengths_signed(&read), ["12ss", "12ss"], "{version}");
    }
}

/// An OR of two bits, each a comparator into dust its repeater reads a
/// block along: on at 1 its dust dies out before it, so it is signed with
/// the strongest strength, and every one from 2 up is found to work, as
/// uploaded and as published.
#[tokio::test]
async fn a_build_that_works_at_several_strengths_has_each_found() {
    use app::{
        category::Category,
        ingest::{prepare::Upload, publish},
    };
    let mut grid = std::collections::HashMap::new();
    let dust = |east: &str, west: &str, south: &str, north: &str| {
        format!(
            "minecraft:redstone_wire[east={east},north={north},power=0,\
             south={south},west={west}]"
        )
    };
    let comparator =
        "minecraft:comparator[facing=south,mode=compare,powered=false]";
    let repeater = "minecraft:repeater[delay=1,facing=south,locked=false,\
                    powered=false]";
    for (pos, state) in [
        ([0, 1, 2], comparator.to_owned()),
        ([2, 1, 2], comparator.to_owned()),
        ([0, 1, 1], dust("side", "none", "side", "none")),
        ([1, 1, 1], dust("side", "side", "none", "side")),
        ([2, 1, 1], dust("none", "side", "side", "none")),
        ([1, 1, 0], repeater.to_owned()),
    ] {
        let [x, y, z] = pos;
        grid.insert([x, y - 1, z], "minecraft:white_concrete".to_owned());
        grid.insert(pos, state);
    }
    let any = include_bytes!("fixtures/rca-1-strength-inputs.schem");
    let data = Blocks::read(any)
        .unwrap()
        .reboxed(&grid, [0; 3], [3, 2, 3])
        .unwrap()
        .encode()
        .unwrap();
    let recognized = recognize_as(&data, Some("or_gate")).unwrap();
    assert!(recognized.found.is_some(), "{:?}", recognized.problems);
    let upload = Upload::read(&recognized.file).unwrap();
    let publish::Kept::Standard(file) =
        publish::kept(&Category::all(), "or_gate", &upload)
            .await
            .unwrap()
            .unwrap()
    else {
        panic!("a recognized OR gate should publish as one");
    };
    assert_eq!(strengths_signed(&file.blocks), ["15ss", "15ss"]);
    let test = Test::of("or_gate", Some(1)).unwrap();
    let Report::Ran(run) = test.run(&file.blocks) else {
        panic!("the published gate should be testable");
    };
    assert_eq!(run.wrong, 0);
    assert_eq!(run.on_strengths, (2..=15).collect::<Vec<u8>>());
}
