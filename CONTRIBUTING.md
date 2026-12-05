# Contributing

Thank you for wanting to help. Please read this before you send code, text or pictures.

## The agreement (needed for every contribution)
This is a plain-language template. A lawyer should review it before it is relied on.

By sending a contribution you agree to the following. "The holder" is the copyright holder named in `NOTICE`: Tariq Biviji (GitHub: TBVG).

1. **You keep your copyright.** Nothing here takes your rights away.
2. **You give the holder a licence.** You give the holder a perpetual, worldwide, non-exclusive, royalty-free, irrevocable
   licence to use, copy, change, publish, distribute and sublicense your contribution, in any form, **including the right to
   offer it under other licences, such as a commercial licence**. This is what lets the project offer the code under the AGPL
   and under a commercial licence at the same time.
3. **Patents.** You give the holder and everyone who gets the project a licence to any of your patents that your
   contribution necessarily uses, for use of your contribution.
4. **It is yours to give.** You wrote the contribution, or you have the right to send it. If your employer or a school could
   own it, you have their permission.
5. **Tell us about other people's work.** If any part came from somewhere else (code, text, pictures, data), say where and under
   which licence. Do not send anything you are not allowed to share.
6. **Tell us about AI help.** If an AI tool wrote or changed a large part of it, say which tool in the pull request. You are
   still responsible for it. Read it, run it and make sure you understand it.
7. **No promise to use it.** The holder does not have to accept or keep a contribution.
8. **No warranty.** Contributions are given as they are.

## How to agree
Put this line in the description of each pull request, with your real name:

> I agree to the contribution agreement in CONTRIBUTING.md. Signed-off-by: Your Name <your@email>

Pull requests without this line will not be merged.

## Rules for the code
- Keep the code working on Linux, Windows and macOS.
- All tests must pass: `cargo test --workspace`.
- Do not add fake, sample or made-up data to the project. Anything the app cannot measure shows as `--`.
- Keep sound and Wi-Fi code honest: say what is measured and what is a guess.
- Keep the README in its style: short, simple English sentences. Update it when you change something that users or developers need to know.
- Do not add network code that sends data away from the home. Linking between a person's own devices is the only network use.
- Report a security problem privately to tariq.biviji@gmail.com, not in a public issue.

## Documentation licence
Text and pictures in `docs/` that you send are licensed under Apache-2.0, as the rest of `docs/`.
