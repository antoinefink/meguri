# Offline card libraries (W14.6)

`card-frame.html` is a template, never a served source file. Vite fills its
two markers through `scripts/card-libraries.mjs`; `embed.mjs` independently
reconstructs that document and requires exact equality. The native server and
Cloudflare serve those prepared bytes only at `/study/card-frame`.

The fixed CSP deliberately permits no script URL, including same-origin, data
or blob scripts. Keep it verbatim. Libraries therefore enter the document at
build time. jQuery's unmodified release runs in a newly inserted inline script
after the frame bootstrap and before any template;
the MathJax components remain inert strings until Meguri's lazy loader needs
one. Script-data encoding escapes every `<` in all library strings and restores the
exact upstream source on insertion into an inline script. An exact component
map replaces the native URL transport. There is no request or fallback URL.

The captured built-ins, promise helpers and math subsystem are selected from
Meguri's existing `CardRuntime/runtime.js` using exact section anchors. That
retains its real startup/API, delimiters, SVG fonts, assistive MathML, AMS and
mhchem limits, optional-package restrictions, MathItem cleanup and readable
formula failures. The frame supplies side identity and its existing opaque
error signal. It keeps its own renderer and message bridge. Neither native
runtime sources nor the shell's JavaScript graph change.

`scripts/card-runtime-inputs.json` pins complete bytes and SHA-256 for the
existing runtime, jQuery 3.7.1, MathJax 4.1.3 and all their license/notice files.
Missing, linked or changed inputs refuse generation. Updating the native
runtime or vendor release requires reviewing the selection and adopting new
pins, with the same tests. No generated HTML or copied vendor source belongs
in the repository. Full library notices remain inside the generated document,
including the existing font notices; shell notices keep their existing scope.

MG supplies read-only runtime and jQuery-license mounts for web build/check/unit
jobs. Normal server jobs use the original source root before copying web
sources to scratch. Candidate archives and the production package include those
same public inputs; package context admission checks exact inventory and hashes.
Docker copies them into the frontend build stage only. The existing Cloudflare
distribution consumes `dist/card-frame.html` through its prepared asset hash
inventory and preserves the HTML bytes, including notices. It needs no new
asset route, network permission, dependency or deployment step.

Integrator verification: focused web unit/check and real-frame browser coverage,
native HTTP contract, package context/archive tests, and Cloudflare's existing
real-dist service/distribution checks through MG. The browser cases exercise real
jQuery, AMS/cases, chemistry, glyphs, MathML, reveal cleanup and unsupported
extensions without any frame resource request. These are source additions;
the filtered fixer does not run them. Refresh the assessment and independent
provenance/privacy/similarity records before integration.
