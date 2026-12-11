# Branch consolidation

The following branch heads were reviewed against master `cad5762c9c339faba47cc100bea21692dfd54549`:

| Branch | Head | Disposition |
| --- | --- | --- |
| develop/continuity-catalog-v0.2.0 | eb3bf3eae8a9bdc02c43ec69e821ef96b57b8a36 | Already ancestor |
| develop/discovery-vault-audit | 2bd84c33cb159536b5cddbbc2f155f5d402b308a | Already ancestor |
| develop/lifecycle-freshness-audit | dff337b589b29480bc7240539bd54498d1d4cab6 | Already ancestor |
| develop/multi-provider-v0.3.0 | dc9fbbbc02e4595f6b2bf67b9f8663ffb1c4eab3 | Already ancestor |
| develop/native-shell-ui | 6cddb7a7c291c9733d68596fc58ba2cd4b1035fc | Functional follow-up, included |
| develop/protocol-audit | 3e374e9135ce62ba6affd5fbb532a7efbcbdab31 | Already ancestor |
| develop/rust-portable-v0.1.0 | 55db19d186a7463e16a2a5195da022df7e06af7e | Already ancestor |
| develop/update-continuity-audit | ea7834ac2bb95c8c29c6a647d6f23ec7a8bad4ea | Already ancestor |
| release/recover-v0.2.0 | 39043d1e10aa1eebcd3ccd96cd3423924609c90e | Historical publication only; history retained |
| release/recover-v0.3.0 | 39755cd29b3e8e92c45f57477f3908f45f2670be | Historical publication only; history retained |
| release/recover-v0.3.1 | 56e3231293a9a65ba6e72d6dca2973cf216b6d98 | Historical publication only; history retained |

The three recovery branches differ from their merge bases solely by obsolete, version-pinned recovery workflows. Their exact commits are merge parents; no retired workflow is restored into the active tree. Branch refs can be removed after the final merge verifies all listed heads are ancestors of master; changed heads must be preserved.
