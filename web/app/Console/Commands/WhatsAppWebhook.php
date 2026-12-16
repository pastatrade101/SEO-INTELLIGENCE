<?php

namespace App\Console\Commands;

use App\Connect\Connect;
use App\Connect\ConnectError;
use App\Http\Controllers\Api\ConnectWebhookController;
use App\Models\ConnectWebhook;
use Illuminate\Console\Command;

/**
 * The portal's webhook in Makutano Connect, which the WhatsApp assistant
 * listens on (docs/whatsapp-assistant.md):
 *
 *   php artisan whatsapp:webhook              what Connect has, and what the portal stored
 *   php artisan whatsapp:webhook --register   add it (replacing an older one at the same address)
 *   php artisan whatsapp:webhook --remove     take it away
 *
 * Connect shows the signing secret once, when the webhook is added: it is
 * stored encrypted with the app key and never printed. Needs the site's key
 * to have whatsapp:send and the webhooks feature on the Connect plan.
 */
class WhatsAppWebhook extends Command
{
    protected $signature = 'whatsapp:webhook {--register : Add the portal\'s webhook to Connect} {--remove : Remove it from Connect} {--url= : Address to register (default: this app\'s /api/connect/events)}';

    protected $description = 'Show, add or remove the portal\'s Makutano Connect webhook for the WhatsApp assistant';

    public function handle(Connect $connect): int
    {
        if (! $connect->configured()) {
            $this->error(Connect::NOT_LINKED);

            return self::FAILURE;
        }
        $url = (string) ($this->option('url') ?: route('connect.webhook'));
        if (! str_starts_with($url, 'https://')) {
            $this->error("Connect delivers to https addresses only; this app's address is $url (set APP_URL, or pass --url).");

            return self::FAILURE;
        }
        try {
            $existing = collect((array) ($connect->webhooks()['endpoints'] ?? []))->filter(fn ($e) => is_array($e));
            $mine = $existing->filter(fn ($e) => ($e['url'] ?? null) === $url);

            if ($this->option('remove') || $this->option('register')) {
                foreach ($mine as $endpoint) {
                    $connect->removeWebhook((string) $endpoint['id']);
                    $this->line('Removed the webhook at '.$url.' from Connect.');
                }
                ConnectWebhook::query()->delete();
            }
            if ($this->option('register')) {
                $created = $connect->addWebhook($url, 'Pastatrade101 portal: WhatsApp assistant', ConnectWebhookController::EVENTS);
                $secret = (string) ($created['secret'] ?? '');
                if ($secret === '' || ! filled($created['id'] ?? null)) {
                    $this->error('Connect added the webhook but returned no signing secret. Remove it in Connect and try again.');

                    return self::FAILURE;
                }
                ConnectWebhook::create(['endpoint_id' => (string) $created['id'], 'url' => $url, 'secret' => $secret]);
                $this->info('Added. Connect now sends '.implode(', ', ConnectWebhookController::EVENTS).' to '.$url.'. The signing secret is stored encrypted.');

                return self::SUCCESS;
            }
            if ($this->option('remove')) {
                return self::SUCCESS;
            }
        } catch (ConnectError $e) {
            $this->error('Makutano Connect: '.$e->getMessage());
            if ($e->reason === 'insufficient_scope' || $e->reason === 'connect_refused') {
                $this->line('The site\'s key needs whatsapp:send (and whatsapp:read) for webhooks.');
            }
            if ($e->reason === 'feature_not_available') {
                $this->line('Webhooks are not on this Connect plan.');
            }

            return self::FAILURE;
        }

        $this->line('This app: '.$url);
        $stored = ConnectWebhook::query()->latest('id')->first();
        $this->line('Stored secret: '.($stored ? 'yes (endpoint '.$stored->endpoint_id.', since '.$stored->created_at?->toDateTimeString().')' : (filled(config('whatsapp_assistant.webhook_secret')) ? 'from CONNECT_WEBHOOK_SECRET' : 'none')));
        if ($existing->isEmpty()) {
            $this->line('Connect has no webhooks for this site. Add one with --register.');
        }
        foreach ($existing as $e) {
            $this->line(sprintf('Connect: %s  %s  events: %s  %s, last delivered %s, %d failures in a row', $e['id'] ?? '?', $e['url'] ?? '?',
                implode(',', (array) ($e['events'] ?? [])) ?: 'all', ($e['isActive'] ?? true) ? 'active' : 'DISABLED',
                $e['lastSuccessAt'] ?? 'never', (int) ($e['consecutiveFailures'] ?? 0)));
        }
        $this->line('Assistant: '.(config('whatsapp_assistant.on') ? 'on' : 'off (WHATSAPP_ASSISTANT)'));

        return self::SUCCESS;
    }
}
