
## TypeScript language server

The language server for JavaScript and TypeScript (ADR 0006) is the native TypeScript 7 program
(`tsc --lsp`) from the npm packages `@typescript/typescript-<platform>`, installed next to the
`phpr` executable by `scripts/typescript.sh`. It is not part of the PHPR binary; its `LICENSE`
and `NOTICE.txt` are shipped with it in the `typescript/` directory (and in
`typescript-linux-x64/`, the Linux build that is installed into WSL distributions).

- **TypeScript**, Copyright (c) Microsoft Corporation, licensed under the Apache License 2.0
  (https://github.com/microsoft/TypeScript), with the third-party notices of its `NOTICE.txt`.
