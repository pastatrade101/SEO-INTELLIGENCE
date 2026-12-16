<?php

namespace App\Assistant;

use App\Models\ConnectWebhook;

/**
 * The signing secret of the portal's webhook in Makutano Connect: the one
 * `php artisan whatsapp:webhook --register` stored (encrypted), else
 * CONNECT_WEBHOOK_SECRET for an endpoint made in Connect's dashboard.
 *
 * Connect signs each delivery as HMAC-SHA256 of "<unix time>.<body>", sent as
 * X-Connect-Timestamp + X-Connect-Signature: sha256=<hex>, and the same MAC
 * Stripe-style as X-Makutano-Signature: t=<unix>,v1=<hex>.
 */
final class WebhookSecret
{
    /** Deliveries older (or newer) than this are refused: a captured one cannot be replayed later. */
    public const TOLERANCE_SECONDS = 300;

    public static function current(): ?string
    {
        $stored = ConnectWebhook::query()->latest('id')->value('secret');
        $secret = filled($stored) ? (string) $stored : trim((string) config('whatsapp_assistant.webhook_secret'));

        return $secret !== '' ? $secret : null;
    }

    public static function sign(string $secret, string $body, int $timestamp): string
    {
        return hash_hmac('sha256', $timestamp.'.'.$body, $secret);
    }

    /** Whether the delivery carries a valid, fresh signature in either header style. */
    public static function verify(string $secret, string $body, ?string $timestamp, ?string $signature, ?string $stripeStyle, ?int $now = null): bool
    {
        $now ??= time();
        $candidates = [];
        if ($timestamp !== null && $signature !== null && preg_match('/^\d{9,11}$/', $timestamp) && preg_match('/^sha256=([a-f0-9]{64})$/i', trim($signature), $m)) {
            $candidates[] = [(int) $timestamp, strtolower($m[1])];
        }
        if ($stripeStyle !== null && preg_match('/(?:^|,)\s*t=(\d{9,11})/', $stripeStyle, $t)) {
            preg_match_all('/(?:^|,)\s*v1=([a-f0-9]{64})/i', $stripeStyle, $v);
            foreach ($v[1] as $mac) {
                $candidates[] = [(int) $t[1], strtolower($mac)];
            }
        }
        foreach ($candidates as [$ts, $mac]) {
            if (abs($now - $ts) <= self::TOLERANCE_SECONDS && hash_equals(self::sign($secret, $body, $ts), $mac)) {
                return true;
            }
        }

        return false;
    }
}
