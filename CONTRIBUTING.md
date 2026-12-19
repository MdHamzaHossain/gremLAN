# Contributing to gremLAN

Thanks for looking. You can help by writing code, by reviewing, or by trying gremLAN on your own machines and saying what happened.

- [The one idea to know first](#the-one-idea-to-know-first)
- [Set up](#set-up)
- [Where things are](#where-things-are)
- [Good first tasks](#good-first-tasks)
- [Making a change](#making-a-change)
- [The rules](#the-rules)
- [Reviewing](#reviewing)
- [Found a security problem?](#found-a-security-problem)

## The one idea to know first

gremLAN lets one machine type on another. Anyone who can type on your machine can run anything on it. So:

> **The receiving machine decides.** A check counts only if it runs on the machine that would be harmed. The other one may be broken, changed or stolen.

Most design choices here follow from that. [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md) has the details.

## Set up

You need [Rust](https://rustup.rs/) (stable). Then:

```sh
git clone https://github.com/MdHamzaHossain/gremLAN.git
cd gremLAN
cargo test --workspace                          # Windows
cargo test --workspace --exclude gremlan-app    # Linux
```

- The window (`gremlan-app`) is Windows only for now, so leave it out on Linux
- Changing the window's script also needs [Node](https://nodejs.org/). See [its README](gremlan-app/ui-src/README.md)
- You don't need two machines to run the tests. They use a real encrypted connection on your own computer, with a stand-in keyboard, clipboard and user

Only run gremLAN between machines that are yours.

## Where things are

| Folder | Job |
|---|---|
| `gremlan-proto/` | messages to bytes and back, strictly checked |
| `gremlan-trust/` | keys, encryption, permissions, and the gate that judges every event |
| `input-capture/` | reads the mouse and keyboard, decides when the pointer crosses |
| `input-injection/` | types and moves on the other machine |
| `gremlan-clipboard/` | what may be copied across |
| `gremlan-files/` | the shared folder |
| `src/` | the commands that join it all |
| `gremlan-app/` | the window, a thin wrapper around the terminal commands |

**The window's script:** read and change the TypeScript in [`gremlan-app/ui-src/`](gremlan-app/ui-src/README.md), starting at `main.ts`. The JavaScript in `gremlan-app/ui/js/` is compiled from it. It is in git only so that cargo alone can build the window, so never edit it by hand.

**One key press, from start to end:**

```text
controller:  capture -> crossing -> encode -> encrypt
                                                 |  network
receiver:    decrypt -> decode -> GATE -> press the key
```

Want to read the heart of it? Start with `gremlan-trust/src/gate.rs`, then its tests.

Comments sometimes mention a code like `D-36`. That is an entry in the maintainer's own decision log, which isn't public. The comment should make sense without it. If it doesn't, say so.

## Good first tasks

- **Try something.** Pick a "not yet tried" row in the [test matrix](docs/TEST_MATRIX.md), run it on your machines, and report what you saw. No code needed
- **Break a name.** Find a nasty file name that `gremlan-proto/tests/folder.rs` doesn't cover yet, and add it
- **Find a hole.** Remove a check from the code. If no test fails, you found a missing test
- **Improve an error message** so that it says what to do next

Bigger than that? Open an issue first. It would be a pity if you built something that doesn't fit.

## Making a change

1. Make a branch, and change **one** thing
2. Add or change the tests
3. Run what CI runs (on Linux, add `--exclude gremlan-app` after `--workspace`):

   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```

4. Changed the TypeScript? Run `npm run build` in `gremlan-app/` (`npm ci` once before), and commit `ui/js/` with it. CI checks that they match
5. If users will notice, add a line to [`CHANGELOG.md`](CHANGELOG.md) under "Unreleased"
6. Open a pull request

**In the pull request, say:**

- what was wrong or missing, and for whom
- what you changed
- what you tested, on which system, **and what you didn't**

"Not tried on Linux" is a good sentence. Nobody will hold it against you.

## The rules

**Security**

- Every security rule needs a test that **allows** the right thing, and one that **refuses** the wrong thing
- Then remove the rule for a moment. A test must fail. Say in the pull request that you did this
- Never weaken encryption, pairing or a check to make something work. Open an issue instead
- Never print, log or send clipboard text, keys that were typed, or secrets. Sizes are fine

**Code**

- Match the code around you. [`docs/STYLE_REFERENCE.md`](docs/STYLE_REFERENCE.md) has the conventions
- The smallest change that does the job. Clean-ups go in their own pull request
- Every limit is a named constant, with a comment that says why
- New dependency? Ask first, in an issue

**Honesty**

- Documentation claims only what a test or the [test matrix](docs/TEST_MATRIX.md) can show. "Tested automatically" and "tried by hand" are different things
- Took an idea from another project? Add it to [`CREDITS.md`](CREDITS.md) and [`PROVENANCE.md`](PROVENANCE.md), in the same pull request
- Don't copy code from other projects. Ask first, even if the licence seems to allow it. Code that is GPL-2.0-only can't be used here at all
- AI tools are fine, and this project uses them. Say which one you used, and send only what you understand and can explain

**Private things**

- No keys, pairing files or real device names in commits, logs or pictures. Use stand-ins such as `laptop-a`, `desk-pc` and `192.0.2.11`

By sending a change you agree that it is published under the project's licence, [GPL-3.0-or-later](LICENSE).

## Reviewing

You don't have to be an expert. A careful reader who asks good questions finds real problems.

### How to go about it

1. **The description.** What should change, and why?
2. **The list of files.** Does it fit the description?
3. **The tests.** They show what the author believes
4. **The code.** For the window, review `gremlan-app/ui-src/` and skip `ui/js/`: it is compiled, and CI checks it
5. **What is missing.** The hardest part, and the most useful

Then run it. One thing CI can't do for you: **undo the fix, keep the test.** Does the test fail now?

### Five questions

1. **Which machine checks this?** It must be the one that would be harmed
2. **Can the other side choose this value?** Then where is its limit?
3. **What if it ends right here?** Are held keys released and half-written files removed?
4. **Can this wait?** For a person, the network, a slow disk? Is a lock held meanwhile?
5. **What is printed, logged or sent?** Could a password be in it?

### Look twice when you see

| In the diff | Ask |
|---|---|
| a check that now runs less often | what if the answer changes in between? |
| `unwrap()` or `expect()` on data from outside | can the other side crash us? |
| `_ =>` in a `match` on messages | what happens to a message added later? |
| `<` where it was `<=` | which one is right exactly at the border? |
| a deleted comment that explained a reason | is the reason gone too? |
| a new message or a new field | is the decoder strict about it? Is there a test with broken bytes? |
| green tests, but no new test | would any test have noticed the bug? |

### Writing a comment

Say **what goes wrong, when, and the smallest fix**:

> If the laptop locks while the clipboard is being read, the text still goes out, because the lock is only checked before the read. Checking again after it fixes this.

No failing case? Then ask a question. That is just as welcome.

Start with how much it matters:

- **blocking:** must change before it goes in
- **question:** I don't understand this yet
- **nit:** a small thing, your choice

Talk about the code, not the person. Say what is good, too.

### Approving

Say what you checked, and what you didn't:

> Read the gate change and its tests. Took the new check out: two tests fail. Not tried on Linux.

That is better than "looks good to me", because the next person knows what is left.

The maintainer merges, and has the last word on security, behaviour, names and licences.

## Found a security problem?

Please **don't** put the details in a public issue or pull request.

- Use **Report a vulnerability** on the repository's Security tab, if you see it there
- Otherwise open an issue that says only "I found a security problem", and the maintainer will arrange a private way to talk

Helpful to include, once it is private: what an attacker needs, what they get, and the steps to see it. Try it only on your own machines.
