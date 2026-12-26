# Building conventions

What the site needs from a build, and what it does with one. The How builds are recognized page states the same rules; `rsdb inspect` checks a file or a stored build by them.

A build is on the list only when probing recognizes it as a standard category: adders, ALUs, multipliers, binary16 floating-point adders and multipliers, carry-save adders, incrementers, decrementers, comparators, carry outs, absolute values, negators, popcounts, thresholds, binary-to-hex and hex-to-binary converters, gates, inverters, decoders, barrel shifters, monostables, registers, buffers, counters, shift registers, and T flip-flops so far. A build of one of these that isn't recognized goes up as built under its category, unverified, saying why, and lists only when asked for; a new version that is recognized verifies it. Any other build goes up as built under Other, named by its author, such as `3x3 piston door` or `8-bit serial write memory`, with the facts its author gives.

## Inputs

- An input is a lever on the side of a solid block, or a button for a pulse, such as a register's write: stone for 10 ticks, wooden for 15. A data input's lever is never on the top or bottom; a control line's may be.
- A lever or button powers a repeater or comparator only at its back, so one beside it, facing another way, is no fault.
- The block drives dust on any side but its lever's, on top and below too, and torches, repeaters, and comparators reading it. No other redstone touches it, though a target may, and a redstone block may sit on top.
- A data input, such as an operand's bit or a register's data bus, is one a bus may drive: a repeater must fit where its lever is, standing on a block or above air, with nothing behind it but air or a sign, where the bus's driver feeds it.
- A control line, such as a carry in, a register's write, or an ALU's operation, is always driven by a lever or button, so it may have a block behind its lever, or its lever on the top or bottom of its block.
- Probing tells data inputs from control lines: an adder's are A and B, a register's its data bus in, an ALU's and a multiplier's their two widest input lines, a decoder's its one input line.
- A comparator with air behind it, giving out into the build, is an input too: a hex digit, or a bit that is off at 0 and on at one strength. A sign such as `3ss` on its support block, below its empty side, makes its whole bus bits on at that strength. With no such sign, probing tries the hex categories first. When none fits, nor gets a quarter of its cases right, as a hex adder dropping a carry does, it tries every such input as a bit, at each strength from 15 down to 1, all at one strength, and signs the first that works. An upload meant as a hex category is never read as bits.
- A bit's comparator may work at one strength only, as where another subtracts it, so the test tries all fifteen and the build's page gives each that works.
- On an ALU control block, list the operations that use the line on a sign. Separate names with spaces, commas or line breaks. All four lines count. Keep each name together, for example `ADD SUB` on one line and `XOR NAND` on the next.
- A control line may read inverted, powered meaning 0, as an adder's carry in or a counter's clock may. The simulator finds which do by testing, however their levers were saved. A data input never reads inverted: its lever off is its 0.
- A multiplier has inputs A and B and, if sequential, one control line, its calculate, pressed once A and B are set; it has no reset. An ALU's lone outputs are named by their signs, such as `zero`.

## Floating-point adders and multipliers

Both take two 16-bit IEEE 754 binary16 operands. Label the three rounding levers `R1`, `R2` and `R3` with signs. An adder also has a subtract lever labelled `FSUB`. Reading the bits from R3 to R1, the settings are `000` for nearest with ties to even, `001` toward negative infinity, `010` toward positive infinity, `011` toward zero and `100` for nearest with ties away from zero.

The 16-bit result has four exception outputs. Label them `Invalid operation`, `Overflow`, `Underflow` and `Inexact` or put them in that order just before the result's least significant bit. The site checks signed zeros and all four flags and accepts any quiet NaN when the result should be NaN.

The site tests 18 values against one another in each rounding mode for both addition and subtraction (3,240 cases). Multiplication uses 20 values (2,000 cases), including both signs of the value just below one in magnitude. It checks for tininess after rounding with an unbounded exponent range. For example, with ties to even, `0x0400 × 0x3BFF` rounds to `0x0400` with both underflow and inexact set. These samples do not establish IEEE 754 conformance. A failing build shows its wrong outputs and example cases and remains unverified.

## Outputs

- Each output bit is the dust, repeater, or comparator on a block with no block of its own kind touching it, even diagonally: any solid block but a redstone component, such as a target or lamp, or stained glass of any colour but white. Plain and white glass are what a build holds dust up with. A kind of block marks outputs only where every block of it does, so one a build is also built of never does. The bit is on while that component is. A repeater or comparator powering a block in front of it carries the circuit on, so the block under it is no output.
- An output is timed as its signal reaches its repeater or comparator, leaving out that one's own delay, as a repeater of the tester's would take it. Where the block under any of an output's repeaters is part of the circuit, an input lever or torch attached to it or a repeater or comparator reading it, no tester's repeater could stand there, so the build's own repeaters' delay counts.
- No output reads inverted: each bit is the answer as it shows. A register's reads may show its cells inverted and a monostable's pulse may be low, each under a flag, and a decoder's outputs are inverted, its selected bit off and the rest on.
- An adder's or ALU's widest output is its output and each lone one a status line, such as a carry out. A multiplier's product may be up to three lines, which probing puts in order, lowest first.
- A counter's or shift register's widest output is the value it holds, and each lone output a status line, such as a shift out. An input bus as wide is A, which it loads.
- A gate has two input lines of one width, A and B, both data inputs, and one output line as wide: an XOR, XNOR, AND, NAND, OR, or NOR gate, each a category of its own, so a gate whose output is inverted is the other gate of its pair.
- An equality or greater-than comparator, or a carry out, has two input lines of one width, A and B, and one output bit; a carry out may also take a carry in, a lone lever.
- An inverter has input A, one control line, its invert, and an output as wide as A; an absolute value has input A and one output line, its magnitude.
- A carry-save adder has three input lines of one width, A, B, and C, and two output lines as wide, its sum and its carry, which probing tells apart, even interleaved on one row: each bit of the sum is A xor B xor C, and each of the carry the majority of A's, B's, and C's, worth twice its place.
- A negator has input A, an output as wide, or a bit wider, or with a lone borrow out, and, if it has one, a control line, its negate: its output is −A, or with the line, A while it is off and −A while it is on; a borrow out is on when it gives −A of an A that is not 0.
- An incrementer or decrementer has input A and, if it has one, a control line that adds or subtracts it; an inc/dec's line, its increment, picks between adding and subtracting 1. Its output may be a bit wider, or have a lone carry out.
- A barrel shifter has input A, an output as wide, and lines for its shift: the amount's signed with what each is worth, as `1`, `2`, and `4`.
- A binary-to-hex converter has input A, of at most 4 bits, and one output block whose strength is A.
- A hex-to-binary converter has input A, a hex digit a block, each a comparator with air behind, and outputs giving A's bits, four a digit; a lone output beside a bus is its lowest bit or its highest, which the test finds.
- A popcount has input A and outputs wide enough for its count, or one output block whose strength is the count; a threshold has input A and one output, on when at least some number of A's bits are, which the test finds.
- A monostable has input A and a lone output, its pulse. A buffer is read as a register is.
- A counter has input A and two levers, its clock and its write enable: each 2-tick pulse of the clock counts up or down, and a pulse with write enable on loads A. Write enable alone may either load A or leave the value unchanged. It must behave consistently. Latency is the slower of counting and loading. For a synced counter, all changing bits settle together without glitches at a fixed delay for each operation. The two delays can differ. One that keeps counting while its clock is held shows how often it counts then. The clock may read inverted, counting while its lever is off and resting while it is on; the test finds which lever is which. Throughput is the shortest tested interval between clock pulses that works for consecutive counts, consecutive loads and a mix of both. Every result must be readable at the same delay from its pulse, even when the next operation has already started. An extra lone output, such as a carry out, is left out.
- A shift register's every other lever or button is a control line, and what each does, shifting, loading, or clearing, alone or with another lever held on, is found by trying it.
- A T flip-flop has one input, a button or a lever, and one output bit, which each press, or each turn of the lever on and off, toggles.

## Buses

- Each bus is a line of bits, evenly spaced: straight, or rising one block per block across. A bus may also be two such lines, its bits alternating.
- A build whose buses aren't so laid, such as one whose top bits stand out of line, whose outputs are unevenly spaced, or whose levers climb a staircase, is recognized all the same when its test passes on the lines the check by function reads: it goes in its category, tagged `unaligned`, but ranks on no board.
- A bus's least significant bit is nearest the box's south-east-bottom corner, counting along the axis its bits spread furthest. Standardizing mirrors an upload east for west when that reads right. An `lsb` or `msb` sign on a bus end turns its count round.

## What the site does

1. Probes the levers, buttons, and outputs, trying each standard category's test whose lines they could be: how many buses, of what widths, how many lone levers, any hex digit inputs, and how many output bits rule most categories out before anything is simulated, and a build whose lines no category takes is turned away at once.

   Where a build works either way round, as an adder or a gate does, A is the operand whose levers stand on lime and B the one on light blue, as the table below colours them; with neither colour, A is the one furthest west, then lowest, then furthest north. A build that works only one way round is read that way, whatever its colours. Each bus's lowest bit is the one probing found lowest, and is kept with the build's roles, so turning it never changes what a bit means.
2. Once recognized, colours each line by its role and standardizes the rest:

   | Role         | Block                                   |
   | ------------ | --------------------------------------- |
   | Solid        | white concrete                          |
   | Transparent  | white stained glass                     |
   | Inputs A–D   | lime, light blue, cyan, blue concrete   |
   | Control line | magenta concrete                        |
   | Outputs 1–3  | yellow, orange, brown concrete or glass |
   | Status line  | pink concrete or glass                  |

   Each viewer sees and downloads it in their own block theme, or in colours they pick for one download. A theme may mark a role with any colour, so long as its block is none of the theme's own and no other role's.
3. Turns it to lie the standard way, A's levers on the south and its lowest bit at the east or bottom, and stores each data input's lever off, at logical 0, settling the circuit with them. A control line's levers stay as saved, for its test to find which read inverted, and a build kept as built keeps its own levers.
4. Takes out blocks no part of its circuit uses, as a new version, once compiling shows the circuit unchanged. Dust and the block under it always stay.
5. Simulates every case when its inputs come to at most 17 bits, as an 8-bit adder with a carry in does, counting the lines that choose an ALU's operation, or else every pairing of the test patterns: none and all set, ones and zeros in runs of one, two, and four at every shift, and each bit alone set and clear; a build of one wide input also takes every value of each byte. It measures latency, whether it is synchronized, throughput, whether it holds state, and how copies stack. An adder's design is read from how its carries are made.
6. Gives recognizing a build 5 seconds, its test 5, and measuring one that passes 60, as that runs in the background. Recognizing one that runs out says it took too long; a test that runs out is skipped, not failed; and what is measured after a test that passed is left unknown where time runs out, the test's result kept, the longest searches, how copies stack and stacking them wider, last.

## Stacking

- A stackable build is saved as one slice: the fewest bits that repeat, such as one bit of a ripple carry adder or register.
- The site stacks as a player can: paste the first copy whole, then `//rstack` a box of it, as many copies as wanted, a step apart. Each copy pastes over earlier ones: the later block stands, and air never replaces anything.
- The box is the slice less the layers that only the first copy needs, on the face its stack starts from: the east for a stack west, the bottom for one up, the south for one north. What only the first copy keeps, such as a carry in and its lever, goes there.
- Where the box's copies don't work, the site searches smaller boxes, the fewest blocks left out first, shrinking only off a face whose outer layer holds a control line's switch, and keeps the first whose copies work.
- A download of one copy can mark the box of one direction with glass at two opposite corners, to select it by in game and then break.
- A stackable build competes on the leaderboards at 8, 16, 32, and 64 bits too, its copies stacked to each width and timed: copies that work stacked are taken to work at any width.

## Blocks

- Furnaces, cauldrons, and cakes become barrels of the same strength. Hoppers are kept as a fixed strength unless the uploader swaps them too.
- The simulator doesn't model pistons or observers; a build with one isn't recognized. It holds a wooden button as a lever it turns off 15 ticks after each press.

## Bounding box

- A stored box fits its blocks tightly. Import removes glass corner markers and trims empty layers.
- Size is that box less any outer layer holding only interface: input blocks with their levers, dust, signs, and torches.
- Sizes read height × width × depth, seen from the south. Positions count from the box's north-west-bottom corner.
- Every stored or served file pastes the same way: `//paste` puts the player one block south of the build's south-east-bottom corner.
