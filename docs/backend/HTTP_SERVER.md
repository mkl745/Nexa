# HTTP server MVP — implementation status

ADR-0012 scopes the first backend to HTTP/1.1 + SQLite Notes CRUD. No listener,
HTTP parser, request/response model, router, middleware, JSON codec or sample
service exists in this checkout. The architecture's framing, limits, timeout,
smuggling, graceful drain and health endpoint requirements remain acceptance
criteria, not supported features. TLS must be terminated by a reviewed proxy;
custom cryptography is explicitly out of scope.

This phase's audit found no backend behavior to deploy. Do not expose an
application to untrusted networks on the basis of architecture documentation.
