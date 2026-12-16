<?php

namespace App\Jobs;

use App\Connect\Connect;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Support\Facades\Log;
use RuntimeException;

/**
 * One portal alert to one WhatsApp number, as the owner's approved template,
 * through Makutano Connect (docs/whatsapp.md). The body is built only from
 * what was stored at queue time, and Connect's Idempotency-Key makes a retry
 * harmless, so a retry never sends a second message.
 *
 * A failure that trying again cannot fix (a malformed request, a number that
 * sent STOP, a template WhatsApp does not know) ends the job at once.
 * Everything else (a timeout, a 5xx, no credits left, a key being fixed, a
 * template still in review) is tried again: after 1 minute, 5, 15, 1 hour, 3.
 */
class SendWhatsAppAlert implements ShouldQueue
{
    use Queueable;

    public int $tries = 6;

    public int $timeout = 120;

    /** @param  list<string>  $fields  the template's variables, in order, already one line each */
    public function __construct(
        public string $event,
        public string $id,
        public string $to,
        public array $fields,
        public string $template,
        public string $language,
    ) {
        $this->onConnection('database');
        $this->onQueue('whatsapp');
    }

    /** @return list<int> */
    public function backoff(): array
    {
        return [60, 300, 900, 3600, 10800];
    }

    public function idempotencyKey(): string
    {
        return 'seo-portal-wa-'.$this->event.'-'.$this->id.'-'.$this->to;
    }

    /** @return array<string, mixed> */
    public function body(): array
    {
        return [
            'to' => $this->to,
            // Connect answers once WhatsApp has taken the message, so a refusal reaches this job.
            'dispatch' => 'sync',
            'content' => [
                'type' => 'template',
                'templateName' => $this->template,
                'language' => $this->language,
                'components' => [[
                    'type' => 'body',
                    'parameters' => array_map(fn (string $text) => ['type' => 'text', 'text' => $text], $this->fields),
                ]],
            ],
        ];
    }

    public function handle(Connect $connect): void
    {
        if (! $connect->configured()) {
            Log::warning('whatsapp: alert not sent, the Makutano Connect key is missing', ['event' => $this->event, 'id' => $this->id]);

            return;
        }
        try {
            // Connect waits for WhatsApp, with its own retries, before it answers a sync send.
            $res = $connect->request(90, $this->idempotencyKey())->post('/whatsapp/messages', $this->body());
        } catch (ConnectionException) {
            throw new RuntimeException('WhatsApp alert not sent yet: Makutano Connect could not be reached.');
        }
        $json = (array) ($res->json() ?? []);
        if ($res->successful() && ($json['success'] ?? true) !== false) {
            Log::info('whatsapp: alert sent', ['event' => $this->event, 'id' => $this->id, 'attempt' => $this->attempts()]);

            return;
        }
        $code = (string) ($json['error']['code'] ?? '');
        $reason = (string) ($json['error']['details']['reason'] ?? '');
        // Connect's messages never echo the key, so they are safe to keep.
        $error = mb_substr(trim(implode('/', array_filter([$code, $reason])).': '.($json['error']['message'] ?? 'HTTP '.$res->status()), ': '), 0, 300);
        if (self::permanent($res->status(), $code, $reason, (string) ($json['error']['message'] ?? ''))) {
            Log::warning('whatsapp: alert refused, not tried again', ['event' => $this->event, 'id' => $this->id, 'status' => $res->status(), 'error' => $error]);
            $this->fail(new RuntimeException('WhatsApp alert refused: '.$error));

            return;
        }

        throw new RuntimeException('WhatsApp alert not sent yet (HTTP '.$res->status().'): '.$error);
    }

    /** Whether trying again cannot help. */
    public static function permanent(int $status, string $code, string $reason, string $message): bool
    {
        if ($status === 422 && ($code === 'VALIDATION_ERROR' || ($code === 'WHATSAPP_POLICY_BLOCKED' && in_array($reason, ['OPTED_OUT', 'SERVICE_WINDOW_CLOSED'], true)))) {
            return true;
        }

        // WhatsApp's own template errors (#132000 to #132018): the name, language or variables do not fit.
        return $status === 502 && preg_match('/\(#132\d{3}\)/', $message) === 1;
    }
}
