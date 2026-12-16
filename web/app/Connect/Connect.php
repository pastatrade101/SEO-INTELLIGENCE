<?php

namespace App\Connect;

use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\PendingRequest;
use Illuminate\Http\Client\Pool;
use Illuminate\Http\Client\Response;
use Illuminate\Support\Facades\Http;

/**
 * Makutano Connect's API (https://connect.makutano.co.tz/api/v1) with the
 * portal's key, for the WhatsApp number Connect holds for Pastatrade101:
 * its state, its inbox and sending (docs/whatsapp.md).
 *
 * Every answer is Connect's envelope: { success, data } or { success, error }.
 * Nothing here logs or returns the key. A refused key is this server's
 * setting, never the signed-in person's: it comes back as 502, so the app
 * does not sign them out.
 */
final class Connect
{
    public const NOT_LINKED = 'This website is not linked to Makutano Connect yet.';

    private const LIST_SECONDS = 10;

    private const SEND_SECONDS = 25;

    public function configured(): bool
    {
        return filled(config('mailbox.connect.key')) && filled(config('mailbox.connect.url'));
    }

    /** The WhatsApp inbox is switched on for the phone app (SITE_APP_WHATSAPP) and there is a key. */
    public function whatsappOn(): bool
    {
        return $this->configured() && (bool) config('mailbox.connect.whatsapp');
    }

    public function base(): string
    {
        return rtrim((string) config('mailbox.connect.url'), '/').'/api/v1';
    }

    public function request(int $seconds, ?string $idempotencyKey = null): PendingRequest
    {
        $req = Http::baseUrl($this->base())
            ->withToken((string) config('mailbox.connect.key'))
            ->acceptJson()->asJson()->timeout($seconds)->connectTimeout(5);

        return $idempotencyKey !== null ? $req->withHeaders(['Idempotency-Key' => $idempotencyKey]) : $req;
    }

    /** The number as Connect last saw it: { connected, connection }. @throws ConnectError */
    public function connection(): array
    {
        return $this->call('GET', '/whatsapp/connection', null, self::LIST_SECONDS);
    }

    /** The inbox, newest first. @return list<array<string, mixed>> @throws ConnectError */
    public function conversations(int $page = 1, int $limit = 50, ?bool $open = null): array
    {
        $q = ['page' => max(1, $page), 'limit' => min(max($limit, 1), 100)];
        if ($open !== null) {
            $q['open'] = $open ? 'true' : 'false';
        }

        return array_values($this->call('GET', '/conversations?'.http_build_query($q), null, self::LIST_SECONDS));
    }

    /** One chat's latest messages, oldest first. @return list<array<string, mixed>> @throws ConnectError */
    public function messages(string $conversationId, int $limit = 100): array
    {
        $limit = min(max($limit, 1), 100);

        return array_values($this->call('GET', '/conversations/'.rawurlencode($conversationId).'/messages?page=1&limit='.$limit, null, self::LIST_SECONDS));
    }

    /**
     * The newest message of each chat, five calls at a time. A chat whose
     * preview could not be read gets null; it never fails the list.
     *
     * @param  list<string>  $ids
     * @return array<string, array<string, mixed>|null>
     */
    public function lastMessages(array $ids): array
    {
        $out = [];
        foreach (array_chunk($ids, 5) as $batch) {
            $answers = Http::pool(fn (Pool $pool) => array_map(
                fn (string $id) => $pool->as($id)->withToken((string) config('mailbox.connect.key'))->acceptJson()
                    ->timeout(self::LIST_SECONDS)->connectTimeout(5)
                    ->get($this->base().'/conversations/'.rawurlencode($id).'/messages?page=1&limit=1'),
                $batch,
            ));
            foreach ($batch as $id) {
                $res = $answers[$id] ?? null;
                $list = $res instanceof Response && $res->successful() && $res->json('success') !== false ? (array) $res->json('data', []) : [];
                $last = $list === [] ? null : end($list);
                $out[$id] = is_array($last) ? $last : null;
            }
        }

        return $out;
    }

    /** Clears a chat's unread count, as when it is read in Connect itself. @throws ConnectError */
    public function markRead(string $conversationId): void
    {
        $this->call('POST', '/conversations/'.rawurlencode($conversationId).'/read', null, 8);
    }

    /** The number's templates, with their state. @return list<array<string, mixed>> @throws ConnectError */
    public function templates(): array
    {
        return array_values($this->call('GET', '/whatsapp/templates', null, self::LIST_SECONDS));
    }

    /**
     * One WhatsApp message from the business number, once WhatsApp has taken it.
     *
     * @param  array<string, mixed>  $content  {type: text, text} or {type: template, templateName, language, components?}
     * @return string Meta's message id
     *
     * @throws ConnectError
     */
    public function send(string $to, array $content, string $idempotencyKey): string
    {
        $data = $this->call('POST', '/whatsapp/messages', ['to' => $to, 'content' => $content, 'dispatch' => 'sync'], self::SEND_SECONDS, $idempotencyKey);
        $id = $data['waMessageId'] ?? null;
        if (! is_string($id) || $id === '') {
            throw new ConnectError(502, 'connect_error', 'Makutano Connect accepted the message but returned no message id.');
        }

        return $id;
    }

    /** @return array<mixed> @throws ConnectError */
    private function call(string $method, string $path, ?array $body, int $seconds, ?string $idempotencyKey = null): array
    {
        if (! $this->configured()) {
            throw new ConnectError(409, 'not_linked', self::NOT_LINKED);
        }
        $http = $this->request($seconds, $idempotencyKey);
        try {
            $res = $method === 'POST' ? $http->post($path, $body ?? []) : $http->get($path);
        } catch (ConnectionException $e) {
            $timedOut = str_contains(strtolower($e->getMessage()), 'timed out') || str_contains($e->getMessage(), 'cURL error 28');

            throw new ConnectError(504, 'connect_unreachable', $timedOut ? 'Makutano Connect timed out. Try again in a minute.' : 'Makutano Connect is not reachable right now.');
        }
        $json = $res->json();
        if (! is_array($json)) {
            throw new ConnectError(502, 'connect_error', 'Makutano Connect answered without JSON (HTTP '.$res->status().').');
        }
        $message = (string) ($json['error']['message'] ?? 'Makutano Connect could not do that.');
        if (in_array($res->status(), [401, 403], true)) {
            throw new ConnectError(502, 'connect_refused', 'Makutano Connect refused this site\'s key: '.$message);
        }
        if (! $res->successful() || ($json['success'] ?? null) === false) {
            $status = $res->status() >= 500 ? 502 : ($res->status() >= 400 ? $res->status() : 502);

            throw new ConnectError($status, strtolower((string) ($json['error']['code'] ?? 'connect_error')), $message);
        }

        return (array) ($json['data'] ?? []);
    }
}
