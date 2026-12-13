FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends python3 git xz-utils coreutils \
    && rm -rf /var/lib/apt/lists/*
USER 65534:65534
WORKDIR /tmp
