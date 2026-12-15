# Code signing policy / Política de firma de código

**Project:** WinOptiAI · by TRODAI, an open-source PC and storage optimizer for Windows 11, written in Rust.
**Repository:** <https://github.com/dairo707-maker/WinOptiAI> · **License:** MIT · **Downloads:** <https://github.com/dairo707-maker/WinOptiAI/releases>

> **Status (15/12/2026):** an application for free code signing through SignPath Foundation is in preparation. Until it is approved, the published binaries are **not signed**. Verify them with `SHA256SUMS.txt`, which is attached to every release.
>
> *Estado: la solicitud de firma gratuita a SignPath Foundation está en preparación. Mientras tanto, los binarios publicados no están firmados; verifícalos con `SHA256SUMS.txt`.*

## What is signed

- `WinOptiAI.exe`: the application installed by the setup program (`dist_rust/app/WinOptiAI.exe`).
- `WinOptiAI-Portable.exe`: the same application as a single file that runs without installing.
- `WinOptiAI-Setup.exe`: the Inno Setup installer.

Only binaries built from this repository are signed. The application is a single native executable: its Rust libraries and the Visual C++ C runtime are linked into it, so it ships no third-party DLLs.

## How binaries are built

All signed binaries are built by the GitHub Actions workflow [`.github/workflows/release.yml`](../.github/workflows/release.yml). It runs on GitHub-hosted `windows-latest` runners, from the public source code of this repository, without build caches. Dependencies are pinned in [`rust/Cargo.lock`](../rust/Cargo.lock) (`cargo fetch --locked`, then offline builds). The build script is [`rust/scripts/build_rust_release.ps1`](../rust/scripts/build_rust_release.ps1) and the installer script is [`packaging/installer_rust.iss`](../packaging/installer_rust.iss).

The workflow only runs when it is started by hand. Signing requests are only submitted from the `main` branch, by a job that runs in the protected GitHub environment `firma-signpath`: it accepts deployments from `main` only, requires the maintainer's approval, and is the only place where the SignPath API token is stored. Every signing request must also be **manually approved** by an approver in SignPath before a signature is applied.

## Team roles

| Role | Members | Responsibility |
|---|---|---|
| Authors / committers | [Dairo (@dairo707-maker)](https://github.com/dairo707-maker) | Trusted to change the source code without additional review. |
| Reviewers | [Dairo (@dairo707-maker)](https://github.com/dairo707-maker) | Review every contribution from people outside the team (pull requests), including build scripts and CI configuration. |
| Approvers | [Dairo (@dairo707-maker)](https://github.com/dairo707-maker) | Approve the `firma-signpath` environment in GitHub and each signing request in SignPath, after checking that it comes from the `main` branch, the expected commit and the release workflow. |

All team members use multi-factor authentication for GitHub and SignPath.

## Privacy policy

WinOptiAI does not collect telemetry and has no server of its own. It sends no personal data, file contents, or usage statistics to the project or to anyone else. The only network connections it makes are these:

- **Update check (automatic, about one minute after start and then every 12 hours, and on demand from About):** the app asks the public GitHub Releases API (`api.github.com`) whether there is a newer version. The request does not include personal data. Downloading and installing an update always requires the user's confirmation.
- **App update checks (Applications tab and the daily watch, at 9:00, 14:00 and 19:00 by default):** the app runs Windows Package Manager (`winget`) to list available updates. winget contacts the sources configured in it, such as Microsoft's community repository. Installing an update always requires the user's confirmation.
- **Driver updates (on demand, Hardware/BIOS tab):** the app asks the Windows Update service that is built into Windows whether there are pending driver updates. It never installs them itself; it opens the Windows Settings page.
- **Manufacturer support pages:** links to Intel, NVIDIA, Lenovo, Dell, HP or ASUS support pages open in the web browser only when the user clicks them.
- **OneDrive:** the app only changes local Files On-Demand attributes on the user's own files. It does not connect to Microsoft Graph or to any online service.
- **Crash reports:** they are never sent automatically. The app keeps a local log; the user reviews an anonymized report and chooses whether to open a GitHub issue or an e-mail draft.

Third-party components (winget, Windows Update, GitHub) follow their own privacy policies.

## After approval

Once SignPath Foundation approves the project, this notice will be added here, in the README, and in the release notes:

> Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).
