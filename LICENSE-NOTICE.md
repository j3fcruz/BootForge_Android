# Licence status

* **BootForge source code** written by PatronHubDevs IT Services: MIT License, Copyright (c) 2026 PatronHubDevs IT Services. SPDX: `MIT`. See [LICENSE](LICENSE).
* **Third-party components** keep their own licences and notices: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) (generated; also shown in the app under About > Open Source Licenses).
* **Not yet claimed as MIT:** the application name, the logo and launcher icon (`bootforge_logo.png`, `ic_launcher_foreground.png`), because who made them and under what terms has not been confirmed. The application as a whole is not declared MIT until every included asset has been checked.
* Earlier versions of this file said no licence had been chosen, and `Cargo.toml` said `Apache-2.0` although no Apache licence file existed. Both statements are replaced by this one. Copies already distributed with no licence file were all-rights-reserved.
* Re-check before each release: `scripts/check-licenses.sh` (Rust crates and consistency) and a Gradle licence report (Android libraries, which could not be read from here).
* wimlib is **not** included. If it is ever added, wimlib is LGPL-3.0-or-later and `wimlib-sys` is EUPL-1.2: both need a separate compliance decision (see WIMLIB-EVALUATION.md).
