# Implementation status

The last published stable baseline at the time this candidate was prepared is [v0.6.2](https://github.com/lgg/mcp-tunnel-deck/releases/tag/v0.6.2), PR #34 and [CI 48926941853](https://github.com/lgg/mcp-tunnel-deck/actions/runs/48926941853).

v0.6.3 replaces the previous single-profile onboarding with the [clean-install and paired-tunnel workflow](FIRST_RUN_0.6.3.md). Release is conditional on the Windows portable gate, including 72 rendered desktop states and real fixture process checks. The CI does not install all five live upstream packages, use a physical Android device, or authenticate to a user's OpenAI account. Track those acceptance steps separately in #26 and #28. Other platforms remain #12.

See [CHANGELOG](../CHANGELOG.md) for historical changes.
