<?php

namespace App\Http\Controllers\Api;

use App\Assistant\Processor;
use App\Connect\Connect;
use App\Connect\ConnectError;
use App\Http\Api\Envelope;
use App\Http\Controllers\Controller;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Str;
use Symfony\Component\HttpFoundation\Response;

/**
 * The Chats tab of the Makutano Sites phone app: the Pastatrade101 WhatsApp
 * number's inbox, read and answered through Makutano Connect, which holds
 * the number and its chats (docs/whatsapp.md). The JSON shapes are the ones
 * the app already reads from Zamunda, field for field.
 *
 * Off (SITE_APP_WHATSAPP) or without a key, the site answers as "not linked".
 */
class WhatsAppApiController extends Controller
{
    private const IN_CONNECT = 'Do this in Makutano Connect: the number and its chats are managed there.';

    public function __construct(private readonly Connect $connect) {}

    public function connection(): JsonResponse
    {
        return $this->answer(fn () => Envelope::ok($this->state()));
    }

    public function test(): JsonResponse
    {
        return $this->answer(function () {
            $c = $this->state();

            return Envelope::ok([
                'ok' => $c['connected'],
                'reason' => $c['unavailable_reason'],
                'display_phone_number' => $c['account']['display_phone_number'] ?? null,
                'verified_name' => $c['account']['verified_name'] ?? null,
                'checked_at' => now()->utc()->format('Y-m-d\TH:i:s.v\Z'),
                'connection' => $c,
            ]);
        });
    }

    public function conversations(Request $request): JsonResponse
    {
        $q = $request->validate([
            'state' => ['nullable', 'string', 'max:40'],
            'search' => ['nullable', 'string', 'max:120'],
            'limit' => ['nullable', 'integer', 'min:1', 'max:100'],
        ]);

        return $this->answer(function () use ($q) {
            if (! $this->connect->whatsappOn()) {
                return Envelope::ok([]);
            }
            $state = $q['state'] ?? null;
            $open = $state === 'RESOLVED' ? false : (filled($state) ? true : null);
            $chats = $this->connect->conversations(1, (int) ($q['limit'] ?? 60), $open);
            $search = Str::lower(trim((string) ($q['search'] ?? '')));
            if ($search !== '') {
                $digits = preg_replace('/\D/', '', $search);
                $chats = array_values(array_filter($chats, fn (array $c) => str_contains(Str::lower((string) self::nameOf($c)), $search)
                    || (strlen($digits) >= 3 && str_contains((string) self::phoneOf($c), $digits))));
            }
            // Connect's list has no preview, so the newest few chats fetch their last message.
            $previews = $this->connect->lastMessages(array_map(fn (array $c) => (string) $c['id'], array_slice($chats, 0, 25)));

            return Envelope::ok(array_map(fn (array $c) => self::chat($c, $previews[(string) $c['id']] ?? null), $chats));
        });
    }

    public function conversation(string $id): JsonResponse
    {
        return $this->answer(function () use ($id) {
            $chat = $this->find($id);
            if ($chat === null) {
                return Envelope::error(404, 'not_found', 'Chat not found.');
            }
            $messages = $this->connect->messages((string) $chat['id'], 100);
            $lastIn = null;
            foreach (array_reverse($messages) as $m) {
                if (($m['direction'] ?? '') === 'INBOUND') {
                    $lastIn = $m;
                    break;
                }
            }
            $windowOpen = $lastIn !== null && now()->getTimestamp() - strtotime((string) $lastIn['createdAt']) < 24 * 3600;

            return Envelope::ok([
                'conversation' => self::chat($chat, $messages === [] ? null : end($messages)),
                'messages' => array_map(fn (array $m) => [
                    'id' => $m['id'] ?? null,
                    'role' => self::roleOf($m),
                    'content' => self::contentOf($m),
                    'created_at' => $m['createdAt'] ?? null,
                    'media' => self::mediaOf($m),
                    'delivery' => [
                        'status' => Str::lower((string) ($m['status'] ?? '')),
                        'error_message' => $m['errorMessage'] ?? null,
                        'skipped_reason' => null,
                        'direction' => ($m['direction'] ?? '') === 'INBOUND' ? 'inbound' : 'outbound',
                    ],
                ], $messages),
                'notes' => [],
                'session_window_open' => $windowOpen,
                'contact' => ['blocked' => false],
                'lead' => null,
                'tour' => null,
            ]);
        });
    }

    /**
     * A chat message's photo or file, for the app (the `url` of a customer's
     * `media`): fetched from Makutano Connect with this site's key and passed on
     * as it comes, never kept here. The app keeps its own copy.
     */
    public function media(string $id): Response
    {
        if (! $this->connect->whatsappOn() || ! Str::isUuid($id)) {
            return Envelope::error(404, 'not_found', 'Message not found.');
        }
        try {
            $file = $this->connect->media($id);
        } catch (ConnectError $e) {
            return Envelope::error($e->status, $e->reason, $e->getMessage());
        }
        $type = Str::lower(trim(explode(';', $file['type'])[0]));
        if (preg_match('~^[a-z0-9.+-]+/[a-z0-9.+-]+$~', $type) !== 1) {
            $type = 'application/octet-stream';
        }
        // Photos (not SVG), video and sound open in place; anything else downloads.
        $inline = preg_match('~^(image/(jpeg|png|webp|gif)|video/[a-z0-9.+-]+|audio/[a-z0-9.+-]+)$~', $type) === 1;
        $disposition = (string) $file['disposition'];
        $headers = [
            'Content-Type' => $type,
            'Content-Disposition' => $inline ? 'inline' : (preg_match('~^attachment(;[^\r\n]*)?$~i', $disposition) === 1 ? $disposition : 'attachment'),
            'X-Content-Type-Options' => 'nosniff',
            'Content-Security-Policy' => "default-src 'none'; sandbox",
        ];
        if ($file['length'] !== null && ctype_digit($file['length'])) {
            $headers['Content-Length'] = $file['length'];
        }
        $body = $file['body'];

        return response()->stream(function () use ($body) {
            while (! $body->eof()) {
                echo $body->read(65536);
                flush();
            }
        }, 200, $headers);
    }

    /**
     * A chat opened in the app: Connect clears its unread count, so the badge
     * goes. Best effort: the app calls this as a chat opens and never shows an
     * error for it, so a failure is logged and the answer is still OK.
     */
    public function read(string $id): JsonResponse
    {
        if (! Str::isUuid($id)) {
            return Envelope::error(404, 'not_found', 'Chat not found.');
        }
        if ($this->connect->whatsappOn()) {
            try {
                $this->connect->markRead($id);
            } catch (ConnectError $e) {
                Log::info('whatsapp: a chat could not be marked read in Makutano Connect', ['status' => $e->status, 'code' => $e->reason]);
            }
        }

        return Envelope::ok(null);
    }

    public function templates(): JsonResponse
    {
        return $this->answer(function () {
            if (! $this->connect->whatsappOn()) {
                return Envelope::ok([]);
            }
            $out = [];
            foreach (array_filter($this->connect->templates(), [self::class, 'approved']) as $t) {
                $variables = array_values(array_filter((array) ($t['variables'] ?? []), 'is_string'));
                $count = (int) ($t['variableCount'] ?? 0);
                $out[] = [
                    'internal_key' => $t['name'],
                    'meta_template_name' => $t['name'],
                    'label' => self::humanize((string) $t['name']),
                    'description' => self::humanize(Str::lower((string) ($t['category'] ?? ''))).' · '.($t['language'] ?? ''),
                    'variables' => $variables !== [] ? $variables : ($count > 0 ? array_map('strval', range(1, $count)) : []),
                    'body_text' => $t['body'] ?? null,
                    'language' => $t['language'] ?? null,
                ];
            }

            return Envelope::ok($out);
        });
    }

    public function send(Request $request): JsonResponse
    {
        $v = $request->validate([
            'to' => ['required', 'string', 'min:6', 'max:40'],
            'body' => ['nullable', 'string', 'max:4096'],
            'template_name' => ['nullable', 'string', 'max:200'],
            'parameters' => ['nullable', 'array', 'max:20'],
            'parameters.*' => ['string', 'max:1000'],
            'idempotency_key' => ['nullable', 'string', 'min:8', 'max:120'],
        ]);

        return $this->answer(function () use ($v, $request) {
            if (! $this->connect->whatsappOn()) {
                return Envelope::error(409, 'not_linked', Connect::NOT_LINKED);
            }
            $to = preg_replace('/[^\d+]/', '', $v['to']);
            $key = $v['idempotency_key'] ?? (string) Str::uuid();
            $template = trim((string) ($v['template_name'] ?? ''));
            $body = trim((string) ($v['body'] ?? ''));
            if ($template !== '') {
                $t = null;
                foreach ($this->connect->templates() as $x) {
                    if (($x['name'] ?? null) === $template && self::approved($x)) {
                        $t = $x;
                        break;
                    }
                }
                if ($t === null) {
                    return Envelope::error(422, 'template_not_approved', 'That template is not approved for this number.');
                }
                $params = array_values($v['parameters'] ?? []);
                $content = ['type' => 'template', 'templateName' => $t['name'], 'language' => $t['language']];
                if ($params !== []) {
                    $content['components'] = [['type' => 'body', 'parameters' => array_map(fn ($text) => ['type' => 'text', 'text' => (string) $text], $params)]];
                }
            } elseif ($body !== '') {
                $content = ['type' => 'text', 'text' => $body];
            } else {
                return Envelope::error(422, 'message_required', 'Write a message or choose a template.');
            }
            $id = $this->connect->send($to, $content, $key);
            // A person is answering this customer: the WhatsApp assistant steps aside.
            Processor::personRepliedTo($to);
            // Who sent which kind, never the text or the number.
            Log::info('whatsapp: sent from the phone app', ['user' => $request->user()?->id, 'template' => $template !== '' ? $template : null]);

            return Envelope::ok(['wa_message_id' => $id, 'status' => 'sent'], 'Sent');
        });
    }

    /** Changing chats, notes and templates is done in Makutano Connect itself. */
    public function inConnect(): JsonResponse
    {
        return Envelope::error(409, 'managed_by_makutano_connect', self::IN_CONNECT);
    }

    /** @param  callable(): JsonResponse  $work */
    private function answer(callable $work): JsonResponse
    {
        try {
            return $work();
        } catch (ConnectError $e) {
            return Envelope::error($e->status, $e->reason, $e->getMessage());
        }
    }

    /** @return array<string, mixed> */
    private function state(): array
    {
        if (! $this->connect->whatsappOn()) {
            return ['source' => 'makutano_connect', 'connected' => false, 'unavailable_reason' => Connect::NOT_LINKED, 'webhook_ready' => false, 'account' => null];
        }
        $s = $this->connect->connection();
        $c = is_array($s['connection'] ?? null) ? $s['connection'] : null;
        $connected = (bool) ($s['connected'] ?? false);
        $status = (string) ($c['status'] ?? '');

        return [
            'source' => 'makutano_connect',
            'connected' => $connected,
            'unavailable_reason' => $connected ? null : 'No WhatsApp number is connected in Makutano Connect yet.',
            // Messages land in the Connect inbox, which is what the app reads.
            'webhook_ready' => $connected,
            'account' => $c === null ? null : [
                'display_phone_number' => $c['displayPhoneNumber'] ?? null,
                'verified_name' => $c['businessName'] ?? null,
                'status' => $status === 'CONNECTED' ? 'connected' : (filled($c['lastErrorAt'] ?? null) && $status !== 'DISCONNECTED' ? 'error' : Str::lower($status)),
                'status_detail' => filled($c['lastErrorCode'] ?? null) ? 'Last error '.$c['lastErrorCode'] : null,
                'connected_at' => $c['connectedAt'] ?? null,
                'last_verified_at' => $c['lastWebhookAt'] ?? ($c['lastSuccessfulSendAt'] ?? null),
                'token_source' => 'makutano_connect',
            ],
        ];
    }

    /** Connect has no single-chat read, so the chat is found in the inbox (up to 500 chats). */
    private function find(string $id): ?array
    {
        if (! $this->connect->whatsappOn() || ! Str::isUuid($id)) {
            return null;
        }
        for ($page = 1; $page <= 5; $page++) {
            $batch = $this->connect->conversations($page, 100);
            foreach ($batch as $c) {
                if (($c['id'] ?? null) === $id) {
                    return $c;
                }
            }
            if (count($batch) < 100) {
                break;
            }
        }

        return null;
    }

    /** @param  array<string, mixed>|null  $last */
    private static function chat(array $c, ?array $last): array
    {
        return [
            'id' => $c['id'] ?? null,
            'visitor_name' => self::nameOf($c),
            'visitor_phone' => self::phoneOf($c),
            'visitor_country' => null,
            'handoff_state' => ($c['isOpen'] ?? false) ? 'HUMAN_ACTIVE' : 'RESOLVED',
            'ai_enabled' => false,
            'assigned_to' => null,
            'assigned_to_name' => null,
            'booking_request_id' => null,
            'conversation_summary' => null,
            'updated_at' => $c['lastMessageAt'] ?? ($c['updatedAt'] ?? null),
            'agent_last_read_at' => null,
            'last_message' => $last === null ? null : ['content' => self::contentOf($last), 'role' => self::roleOf($last), 'created_at' => $last['createdAt'] ?? null],
            'unread_count' => (int) ($c['unreadCount'] ?? 0),
        ];
    }

    private static function nameOf(array $c): ?string
    {
        $name = trim(implode(' ', array_filter([trim((string) ($c['customer']['firstName'] ?? '')), trim((string) ($c['customer']['lastName'] ?? ''))])));

        return $name !== '' ? $name : null;
    }

    private static function phoneOf(array $c): ?string
    {
        return $c['customer']['whatsappPhone'] ?? ($c['externalId'] ?? null);
    }

    private static function roleOf(array $m): string
    {
        return ($m['direction'] ?? '') === 'INBOUND' ? 'user' : (filled($m['sentByUserId'] ?? null) ? 'agent' : 'assistant');
    }

    /**
     * The photo, video, voice note, sticker or file a message carries (Connect's
     * `media`), as the app reads it: what the business sent opens from its public
     * link; what a customer sent, through this site with the app's sign-in.
     *
     * @return array{type: string, url: string, mime_type: ?string, caption: ?string, filename: ?string}|null
     */
    private static function mediaOf(array $m): ?array
    {
        $media = $m['media'] ?? null;
        $type = is_array($media) ? Str::lower(trim((string) ($media['type'] ?? ''))) : '';
        if ($type === '' || ! Str::isUuid((string) ($m['id'] ?? ''))) {
            return null;
        }
        $link = $media['link'] ?? null;

        return [
            'type' => $type,
            'url' => is_string($link) && str_starts_with($link, 'https://') ? $link : route('app.whatsapp.media', ['id' => $m['id']]),
            'mime_type' => filled($media['mimeType'] ?? null) ? (string) $media['mimeType'] : null,
            'caption' => filled($media['caption'] ?? null) ? (string) $media['caption'] : null,
            'filename' => filled($media['filename'] ?? null) ? (string) $media['filename'] : null,
        ];
    }

    private static function contentOf(array $m): string
    {
        $body = $m['body'] ?? null;
        if (is_string($body) && $body !== '') {
            return $body;
        }

        return ($m['type'] ?? '') === 'template' ? '[Template message]' : '['.($m['type'] ?? 'text').' message]';
    }

    private static function approved(array $t): bool
    {
        return Str::upper((string) ($t['status'] ?? '')) === 'APPROVED' && ($t['enabled'] ?? true) !== false;
    }

    private static function humanize(string $s): string
    {
        $x = trim(preg_replace('/[_-]+/', ' ', $s));

        return $x === '' ? $s : Str::ucfirst($x);
    }
}
