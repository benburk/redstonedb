# Messages

Every message the site shows a builder follows one grammar, so each says what was expected, what went wrong, and what to do, the same way everywhere. `src/interface/message.rs` holds it in code, and `web::ui::message` shows it.

## Shape

```text
<level> <Subject>: expected <X>, found <Y>
  at: <where>
  fix: <one imperative sentence>
```

- **Level** says how much it matters:
  - `error`: it can't be recognized or tested as it stands.
  - `limit`: it works, but something is held back, as ranking.
  - `note`: nothing is wrong; something worth knowing.
- **Subject** is the thing at fault, as a builder names it: `Output`, `Operands`, `Lever at (26, 3, 0)`, `Test`, `Ranking`. Never a rule's name.
- **Expected / found** are plain facts, numbers rather than words: `Output: expected 8 bits, found 9`. Where the two halves don't fit, one plain clause: `Piston: the simulator doesn't model it`.
- **At** is the block or line, left out when it is the whole build.
- **Fix** is one imperative sentence: `Move the lever to the side of its block.` Where the fault is the site's, it says so: `Nothing to fix in the build: …`.

## Rules

- Before writing a fix, ask whether the site could do it itself. If it can, it should, and the message becomes a note of what it did.
- One fact per line. Never repeat the subject or the headline in the fix.
- No words from inside the code: not probed, roles, read loosely, kept as built, conventional, unverified. Say what they mean.
- The level carries the consequence: don't add "so it ranks on no leaderboard" to the sentence when its level is `limit` and its subject `Ranking`.
- Keep it short: a message is read on a phone.

## Examples

- error: `Output: expected 8 bits, found 9`. fix: Remove the extra output bit, or add a carry out.
- error: `Lever at (26, 3, 0): expected on the side of its block, found on the bottom`. fix: Move the lever to the side of its block.
- error: `Simulation: stopped at the 5-second limit`. fix: Nothing to fix in the build: it is larger than the site can simulate in its time limit.
- limit: `Ranking: expected buses in evenly spaced straight lines, found them laid otherwise`. fix: Lay each bus in one evenly spaced line and upload a new version.
- note: `Timing: not measured, as its test hasn't run`.
