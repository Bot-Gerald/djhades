# Security

## Report a problem

Please report security problems privately, not in a public issue:

1. Open the **Security** tab of this repository.
2. Choose **Report a vulnerability**.
3. Describe what happens, which version you use, and the steps to repeat it.

German or English is fine. One person maintains this project. Answers can take a while.
Please do not publish details until a fixed version is out or you and the maintainer have agreed on a date.

## Supported versions

Fixes go into a new release. Older releases are not updated.

## What you should know

- The engine runs a local web server on `127.0.0.1`. It has no password. **Any program that runs on your computer can control the engine**, for example start playback, start a recording or change projects. Other computers and web pages should not be able to.
- The optional program `hades-mcp` limits what a connected AI assistant may do in DJ HADES. These limits apply only to requests that go through `hades-mcp`. An assistant that may also run other commands on your computer can get around them, like any other program.

## What matters most here

- A web page or another computer that can control the engine would be a serious problem.
- Audio, project and sound bank files can come from strangers. A file that runs code, or reads or writes outside its folders, would be a serious problem.
- A request through `hades-mcp` that does more than its rights allow would be a serious problem.

## Not a security problem

- A crash caused by a broken file, with no further effect. Please open a normal bug report.
- What programs under your own user account can do to the engine. They could change your files anyway.
