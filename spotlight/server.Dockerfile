FROM mcr.microsoft.com/playwright:v1.66.1-noble
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    postgresql jq ffmpeg && rm -rf /var/lib/apt/lists/*
WORKDIR /src
ENTRYPOINT ["bash", "/src/spotlight/server.sh"]
