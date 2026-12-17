# Database integration — implementation status

The accepted initial adapter is SQLite 3 (ADR-0012), with parameterized
statements, bounded connection management, explicit transactions and real
integration tests. No SQLite binding, pool, migration integration, backend
sample, or real database test exists in the repository. SQLite availability
and a C ABI wrapper are not equivalent to an adapter. Database behavior is
therefore unsupported; no mock is presented as verification.

Migration convention is likewise not selected in code. For a future MVP,
versioned SQL migration files applied transactionally at startup are the
smallest practical option. Never interpolate untrusted values into SQL.
