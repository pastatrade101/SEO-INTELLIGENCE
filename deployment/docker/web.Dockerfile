# syntax=docker/dockerfile:1
# The SEO Check web app (Laravel, web/) served by FrankenPHP on port 8080, as www-data.
# Build from the repository root:
#   docker build -f deployment/docker/web.Dockerfile -t seo-intelligence-web .
# No .env goes into the image: compose passes web/.env as environment variables (env_file).

FROM node:22-bookworm-slim AS assets
WORKDIR /app
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

FROM dunglas/frankenphp:1-php8.4-bookworm
# opcache for speed, zip for Composer, pdo_pgsql for the Supabase database, gd for the work samples'
# light WebP copies on pastatrade101.com; drop the binary's bind-port capability so it runs under
# no-new-privileges. Uploads up to 16 MB (mail attachments).
RUN install-php-extensions opcache zip pdo_pgsql gd \
 && setcap -r /usr/local/bin/frankenphp \
 && printf 'upload_max_filesize = 16M\npost_max_size = 24M\nmemory_limit = 256M\n' > "$PHP_INI_DIR/conf.d/zz-mail.ini"
COPY --from=composer:2 /usr/bin/composer /usr/bin/composer
WORKDIR /app
COPY web/composer.json web/composer.lock ./
RUN composer install --no-dev --no-scripts --no-autoloader --prefer-dist --no-interaction --no-progress
COPY web/ ./
COPY --from=assets /app/public/build ./public/build
RUN rm -f bootstrap/cache/*.php \
 && composer dump-autoload --optimize --no-dev --no-scripts \
 && php artisan package:discover --ansi \
 && rm -f .env database/database.sqlite \
 && mkdir -p storage/framework/cache/data storage/framework/sessions storage/framework/views storage/logs bootstrap/cache \
 && chown -R www-data:www-data storage bootstrap/cache
COPY deployment/docker/web.Caddyfile /etc/frankenphp/seo.Caddyfile
COPY --chmod=755 deployment/docker/web-entrypoint.sh /usr/local/bin/seo-web-entrypoint
ENV XDG_CONFIG_HOME=/tmp/caddy-config \
    XDG_DATA_HOME=/tmp/caddy-data
USER www-data
EXPOSE 8080
ENTRYPOINT ["seo-web-entrypoint"]
