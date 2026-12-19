# The machine the screenshots of the website are taken on: a virtual X server with software
# rendering, and the tools the pictured features need. Used by scripts/site-screenshots.py.
# The base has to have a glibc that is at least as new as the one `phpr` was built with.
FROM ubuntu:26.04

RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ca-certificates composer fonts-dejavu-core git imagemagick libasound2t64 libfontconfig1 \
    libssl3t64 libvulkan1 libwayland-client0 libx11-xcb1 libxcb1 libxkbcommon-x11-0 \
    libxkbcommon0 mesa-vulkan-drivers php-cli php-mbstring php-sqlite3 php-xdebug php-xml \
    python3 sqlite3 unzip xauth xdotool xvfb \
    && rm -rf /var/lib/apt/lists/*

# The tools a project brings in `vendor/`, installed once so that taking pictures needs no network.
RUN mkdir /opt/demo-tools && cd /opt/demo-tools \
    && composer require --no-interaction --no-progress --dev \
        phpunit/phpunit phpstan/phpstan squizlabs/php_codesniffer
