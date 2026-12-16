<?php

namespace App\Mailbox;

use App\Models\CheckLog;
use App\Models\MailAccount;
use App\Models\MailMessage;
use App\Models\User;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\Client\PendingRequest;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;
use Throwable;

/**
 * Alerts on the Makutano Sites phone app, sent through Makutano Connect
 * (which holds the phones' Firebase tokens): "new email" (sender and subject
 * only, never the text), "new SEO check" (site address and what brings the
 * visitor) and WhatsApp assistant leads. Best effort: a failed push is logged, the mail or check is
 * already stored.
 */
final class Push
{
    public const TOPICS = ['mail'];

    /**
     * The topics a phone signs up for: mail, the one check alerts use and, once
     * SITE_APP_WHATSAPP is on, chats (Connect pushes new WhatsApp messages itself).
     * Chats only with that switch: Connect refuses the whole registration when a
     * key without conversations:read asks for chats.
     */
    public static function topics(): array
    {
        $check = (string) config('seo.check_alerts.topic', '');

        return array_values(array_unique(array_filter([
            ...self::TOPICS,
            config('seo.check_alerts.on') ? $check : '',
            config('mailbox.connect.whatsapp') ? 'chats' : '',
        ])));
    }

    private const MAX_SINGLE = 5;

    public function configured(): bool
    {
        return filled(config('mailbox.connect.key')) && filled(config('mailbox.connect.url'));
    }

    /**
     * Registers a phone for this person's alerts.
     *
     * @return list<string> the topics Connect accepted
     *
     * @throws PushError
     */
    public function register(User $user, string $token, string $platform, ?string $deviceName): array
    {
        $data = $this->call('POST', '/site-app/devices', [
            'token' => $token,
            'platform' => $platform,
            'deviceName' => $deviceName,
            'siteUserId' => (string) $user->id,
            'topics' => self::topics(),
        ]);

        return array_values(array_filter((array) ($data['topics'] ?? self::topics()), 'is_string'));
    }

    /** Forgets a phone (sign-out). Never fails the caller. */
    public function remove(string $token): void
    {
        try {
            $this->call('DELETE', '/site-app/devices', ['token' => $token]);
        } catch (Throwable) {
            // The phone is gone either way; Connect prunes dead tokens itself.
        }
    }

    /** @param  list<MailMessage>  $messages  new inbox mail, oldest first */
    public function newMail(MailAccount $account, array $messages): void
    {
        if ($messages === [] || ! $this->configured()) {
            return;
        }
        $people = User::where('is_admin', true)->pluck('id')->map(fn ($id) => (string) $id)->all();
        if ($people === []) {
            return;
        }
        try {
            if (count($messages) > self::MAX_SINGLE) {
                $newest = end($messages);
                $this->call('POST', '/site-app/push', [
                    'topic' => 'mail',
                    'title' => count($messages).' new emails',
                    'body' => $account->email_address,
                    'target' => ['type' => 'mail_inbox', 'id' => (string) $account->id],
                    'tag' => 'mail-inbox-'.$account->id,
                    'siteUserIds' => $people,
                ], 'seo-portal-push-mail-batch-'.$newest->id.'-'.count($messages));

                return;
            }
            foreach ($messages as $m) {
                $this->call('POST', '/site-app/push', [
                    'topic' => 'mail',
                    'title' => mb_substr($m->from_name !== '' ? $m->from_name : $m->from_address, 0, 100),
                    'body' => mb_substr($m->subject !== '' ? $m->subject : '(no subject)', 0, 180),
                    'target' => ['type' => 'mail_thread', 'id' => (string) $m->mail_thread_id],
                    'tag' => 'mail-thread-'.$m->mail_thread_id,
                    'siteUserIds' => $people,
                ], 'seo-portal-push-mail-'.$m->id);
            }
        } catch (Throwable $e) {
            Log::warning('mail: the new-mail push failed', ['account' => $account->id, 'error' => mb_substr($e->getMessage(), 0, 200)]);
        }
    }

    /** "New check: example.com" with what brings the visitor, to the admins' phones. */
    public function newCheck(CheckLog $log): void
    {
        if (! $this->configured() || ! config('seo.check_alerts.on')) {
            return;
        }
        $people = User::where('is_admin', true)->pluck('id')->map(fn ($id) => (string) $id)->all();
        if ($people === []) {
            return;
        }
        $why = CheckLog::intentLabel($log->intent) ?? ($log->again ? 'Checked again' : 'No reason given');
        if ($log->again && $log->intent !== null) {
            $why = 'Again · '.$why;
        }
        try {
            $this->call('POST', '/site-app/push', [
                'topic' => (string) config('seo.check_alerts.topic'),
                'title' => mb_substr('New check: '.$log->host, 0, 65),
                'body' => mb_substr($why.' · '.$log->url, 0, 180),
                'target' => ['type' => (string) config('seo.check_alerts.target'), 'id' => (string) $log->id],
                'tag' => 'seo-check-'.$log->id,
                'siteUserIds' => $people,
            ], 'seo-portal-push-check-'.$log->id);
        } catch (Throwable $e) {
            Log::warning('checks: the new-check push failed', ['check' => $log->id, 'error' => mb_substr($e->getMessage(), 0, 200)]);
        }
    }

    /**
     * A WhatsApp assistant lead ("New WhatsApp request from Asha") to the admins'
     * phones; a tap opens the chat. Sent on the chats topic, which every phone
     * has once the WhatsApp inbox is on (the assistant needs it on too).
     */
    public function lead(string $title, string $body, string $conversationId, string $idempotencyKey): void
    {
        if (! $this->configured() || ! config('mailbox.connect.whatsapp')) {
            return;
        }
        $people = User::where('is_admin', true)->pluck('id')->map(fn ($id) => (string) $id)->all();
        if ($people === []) {
            return;
        }
        try {
            $this->call('POST', '/site-app/push', [
                'topic' => 'chats',
                'title' => mb_substr($title, 0, 65),
                'body' => mb_substr($body, 0, 180),
                'target' => ['type' => 'chat', 'id' => $conversationId],
                'tag' => 'wa-lead-'.$conversationId,
                'siteUserIds' => $people,
            ], $idempotencyKey);
        } catch (Throwable $e) {
            Log::warning('whatsapp assistant: the lead push failed', ['error' => mb_substr($e->getMessage(), 0, 200)]);
        }
    }

    /** @throws PushError */
    private function call(string $method, string $path, array $body, ?string $idempotencyKey = null): array
    {
        if (! $this->configured()) {
            throw new PushError('not_linked', 'Phone alerts are not set up for this site yet (Makutano Connect key missing).', 409);
        }
        $http = $this->http($idempotencyKey);
        try {
            $res = $method === 'DELETE' ? $http->delete($path, $body) : $http->post($path, $body);
        } catch (ConnectionException) {
            throw new PushError('connect_unreachable', 'Makutano Connect is not reachable right now.', 504);
        }
        if (in_array($res->status(), [401, 403], true)) {
            throw new PushError('connect_refused', 'Makutano Connect refused this site\'s key.', 502);
        }
        if (! $res->successful() || $res->json('success') === false) {
            throw new PushError((string) ($res->json('error.code') ?? 'connect_error'), (string) ($res->json('error.message') ?? 'Makutano Connect could not do that.'), $res->status() >= 500 ? 502 : 422);
        }

        return (array) $res->json('data', []);
    }

    private function http(?string $idempotencyKey): PendingRequest
    {
        $req = Http::baseUrl(rtrim((string) config('mailbox.connect.url'), '/').'/api/v1')
            ->withToken((string) config('mailbox.connect.key'))
            ->acceptJson()->asJson()->timeout(10)->connectTimeout(5);

        return $idempotencyKey !== null ? $req->withHeaders(['Idempotency-Key' => $idempotencyKey]) : $req;
    }
}
