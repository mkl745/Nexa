# Backend security boundary

No backend server or authentication implementation is currently shipped.
Authentication/authorization are intentionally absent: do not add ad-hoc JWT,
password hashing, TLS, or cryptographic primitives. A future implementation
must use reviewed TLS/crypto libraries, redact secrets, cap request/header/body
sizes, validate HTTP framing, enforce timeouts and bounded concurrency, use
parameterized SQL, and map internal failures to non-sensitive error responses.
Until those controls and real integration/fuzz tests exist, Nexa backend is not
security-reviewed and is not suitable for production or untrusted networks.
