# Security Policy

## Reporting a vulnerability

Do not report a vulnerability in a public issue. Use GitHub's private vulnerability reporting: open the **Security** tab of this repository and choose **Report a vulnerability**.

Please include:

- what is affected (compiler, Kiln, standard library, runtime, `spm`, an editor tool) and the version or commit;
- a minimal program or input that shows the problem;
- the impact you expect, and a fix if you have one.

You get an answer within a few days. A confirmed problem is fixed in a private branch, released, and then published as a GitHub security advisory that credits you, unless you prefer to stay anonymous.

## Supported versions

Only the latest release and `main` receive security fixes.

## Scope

In scope: memory-safety or capability-enforcement bugs in the compiler and the generated code (including `--deny` and `--certify`), flaws in the standard library (`std/web`, `std/crypto`, `std/http`, `std/db`), and flaws in `spm` and its package verification.

Out of scope: problems that need a malicious compiler or SDK already installed on your machine, and the known limits listed in the documentation (for example, `stb_truetype` does no range checking and must not read untrusted fonts).
