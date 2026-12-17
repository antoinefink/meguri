# SPDX-License-Identifier: MIT
# MG supplies the configured local tag and verifies its immutable ID around build.
ARG MEGURI_DEV_IMAGE
FROM ${MEGURI_DEV_IMAGE}
USER root
RUN rustup target add --toolchain 1.99.0 wasm32-unknown-unknown
ENV RUSTUP_TOOLCHAIN=1.99.0
RUN rustc --version && node --version \
 && node -e 'if(process.version!=="v26.13.1")process.exit(1)'
