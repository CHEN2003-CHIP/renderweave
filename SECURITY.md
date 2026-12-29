# Security policy

RenderWeave parses untrusted HTML, CSS and scene JSON. Reports about parser crashes,
resource exhaustion, cache traversal or corruption handling, path escape, command
argument injection and renderer memory safety are in scope.

Use GitHub's private vulnerability reporting for the repository. Include the affected
commit, minimal input, observed impact and suggested mitigation when known. Do not attach
production secrets or private media. No response-time SLA is offered during the early
development phase.

The current native HTML subset rejects scripts and stylesheet selectors. FFmpeg is launched
without a shell, but it still processes attacker-controlled media. Production services
should pin FFmpeg, apply worker sandboxes, CPU/memory/time limits and output validation.
