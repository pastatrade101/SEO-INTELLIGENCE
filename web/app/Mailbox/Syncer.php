<?php

namespace App\Mailbox;

use App\Mailbox\Provider\MailProvider;
use App\Mailbox\Provider\MailSession;
use App\Models\MailAccount;
use App\Models\MailAction;
use App\Models\MailAttachment;
use App\Models\MailFolder;
use App\Models\MailLocation;
use App\Models\MailMessage;
use App\Services\WhatsAppAlerts;
use Carbon\CarbonImmutable;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Log;
use Throwable;

/**
 * Reads mailboxes into the portal: folders, new mail above the last UID read,
 * older mail newest-first inside the account's window (at most a few
 * hundred per pass), messages deleted on the server, and read/flag changes
 * made in webmail. A change made here first goes to the server (Actions).
 *
 * New-mail pushes go out only for mail that arrived in an inbox that had
 * already been read once: never on the first read or while catching up, so
 * connecting a mailbox pushes nothing.
 *
 * Mail from the site's own forms that the server files in Junk is moved back
 * to the inbox when the server vouches for its sender (JunkRescue).
 */
final class Syncer
{
    /** Minutes to wait after the 1st, 2nd, … failure in a row. */
    private const BACKOFF = [1, 2, 5, 15, 30, 60];

    private const FLAG_MAP = ['seen' => '\\Seen', 'flagged' => '\\Flagged', 'answered' => '\\Answered', 'draft' => '\\Draft'];

    public function __construct(
        private readonly MailProvider $provider,
        private readonly Sealer $sealer,
        private readonly Push $push,
        private readonly WhatsAppAlerts $whatsapp,
    ) {}

    /** Every mailbox whose turn it is. @return array{accounts: int, added: int, errors: int} */
    public function runDue(): array
    {
        $sum = ['accounts' => 0, 'added' => 0, 'errors' => 0];
        if (! self::enabled()) {
            return $sum;
        }
        $due = MailAccount::whereIn('status', ['pending', 'connected', 'error'])
            ->whereNotNull('secret')
            ->where(fn ($q) => $q->whereNull('next_sync_at')->orWhere('next_sync_at', '<=', now()))
            ->where(fn ($q) => $q->where('status', '!=', 'error')->orWhereNotNull('next_sync_at'))
            ->orderBy('next_sync_at')->limit(10)->get();
        foreach ($due as $account) {
            $r = $this->sync($account);
            $sum['accounts']++;
            $sum['added'] += $r['added'];
            $sum['errors'] += $r['error'] !== null ? 1 : 0;
        }

        return $sum;
    }

    public static function enabled(): bool
    {
        return strtolower((string) config('mailbox.sync')) !== 'off';
    }

    /** @return array{added: int, error: ?string, busy: bool} */
    public function sync(MailAccount $account): array
    {
        $leased = MailAccount::whereKey($account->id)
            ->where(fn ($q) => $q->whereNull('sync_lease_until')->orWhere('sync_lease_until', '<', now()))
            ->update(['sync_lease_until' => now()->addMinutes(5)]);
        if ($leased === 0) {
            return ['added' => 0, 'error' => null, 'busy' => true];
        }

        $session = null;
        $added = 0;
        try {
            $password = $this->sealer->open((string) $account->secret, $account->id);
            $session = $this->provider->connect($account->imapServer(), $password);
            Actions::flush($account, $session);
            $fresh = [];
            $budget = (int) config('mailbox.per_pass', 400);
            foreach ($this->folders($account, $session) as $folder) {
                try {
                    $added += $this->folder($account, $folder, $session, $budget, $fresh);
                } catch (MailError $e) {
                    if ($e->kind !== 'server') {
                        throw $e;
                    }
                    Log::warning('mail: a folder could not be read', ['account' => $account->id, 'folder' => $folder->id, 'error' => $e->getMessage()]);
                }
            }
            $this->tidy($account);
            if ($this->sealer->needsReseal((string) $account->secret)) {
                $account->secret = $this->sealer->seal($password, $account->id);
            }
            $account->forceFill([
                'status' => 'connected', 'failures' => 0, 'last_error' => null, 'last_error_at' => null,
                'last_synced_at' => now(), 'next_sync_at' => now()->addMinutes(max(1, (int) config('mailbox.every_minutes', 2))),
            ])->save();
            if ($fresh !== []) {
                $this->push->newMail($account, $fresh);
                $this->whatsapp->mail($account, $fresh);
            }

            return ['added' => $added, 'error' => null, 'busy' => false];
        } catch (SealException|MailError $e) {
            $this->failed($account, $e->getMessage(), $e instanceof SealException || ($e instanceof MailError && in_array($e->kind, ['auth', 'host'], true)));

            return ['added' => $added, 'error' => $e->getMessage(), 'busy' => false];
        } catch (Throwable $e) {
            Log::error('mail: sync failed', ['account' => $account->id, 'error' => $e::class.': '.mb_substr($e->getMessage(), 0, 300)]);
            $this->failed($account, 'Reading this mailbox failed unexpectedly. It will be tried again.', false);

            return ['added' => $added, 'error' => 'Reading this mailbox failed unexpectedly.', 'busy' => false];
        } finally {
            $session?->close();
            MailAccount::whereKey($account->id)->update(['sync_lease_until' => null]);
        }
    }

    /** Checks settings by signing in and listing folders. @return array{ok: bool, kind: ?string, message: string} */
    public function test(array $server, string $password): array
    {
        try {
            $session = $this->provider->connect($server, $password);
            $count = count($session->folders());
            $session->close();

            return ['ok' => true, 'kind' => null, 'message' => "Signed in. {$count} folders found."];
        } catch (MailError $e) {
            return ['ok' => false, 'kind' => $e->kind, 'message' => $e->getMessage()];
        }
    }

    /** @return list<MailFolder> the folders to read, inbox first */
    private function folders(MailAccount $account, MailSession $session): array
    {
        $remote = array_filter($session->folders(), fn ($f) => $f['selectable']);
        $paths = [];
        foreach ($remote as $f) {
            $paths[] = $f['path'];
            MailFolder::updateOrCreate(
                ['mail_account_id' => $account->id, 'path' => $f['path']],
                ['name' => mb_substr($f['name'], 0, 200), 'delimiter' => $f['delimiter'], 'special_use' => $f['special_use']],
            );
        }
        // Folders gone from the server go here too (their messages with them, unless in another folder).
        // An empty list is never taken as "every folder is gone".
        if ($paths !== []) {
            MailFolder::where('mail_account_id', $account->id)->whereNotIn('path', $paths)->delete();
        }
        $account->unsetRelation('folders');

        return MailFolder::where('mail_account_id', $account->id)->get()
            ->sortBy(fn ($f) => [$f->special_use === 'inbox' ? 0 : 1, $f->path])->values()->all();
    }

    /** Reads one folder. @param  list<MailMessage>  $fresh  new inbox mail to push about */
    private function folder(MailAccount $account, MailFolder $folder, MailSession $session, int &$budget, array &$fresh): int
    {
        $info = $session->open($folder->path);
        if ($folder->uidvalidity !== null && $folder->uidvalidity !== $info['uidvalidity']) {
            // The server renumbered this folder: read it again; messages are matched by Message-ID, so nothing doubles.
            MailLocation::where('mail_folder_id', $folder->id)->delete();
            $folder->forceFill(['last_uid' => 0, 'synced_at' => null, 'backfill_done' => false]);
        }
        $firstRead = $folder->synced_at === null;
        $since = $account->sync_days ? CarbonImmutable::now()->subDays($account->sync_days) : null;
        $uids = $info['exists'] > 0 ? $session->search($since) : [];
        $onServer = array_flip($uids);

        $known = MailLocation::where('mail_folder_id', $folder->id)->whereNotNull('uid')->pluck('mail_message_id', 'uid')->all();
        $gone = array_diff_key($known, $onServer);
        $dirty = [];
        if ($gone !== []) {
            MailLocation::where('mail_folder_id', $folder->id)->whereIn('uid', array_keys($gone))->delete();
            $dirty = MailMessage::whereIn('id', array_values($gone))->pluck('mail_thread_id')->all();
        }

        $missing = array_values(array_diff($uids, array_keys($known)));
        $freshUids = array_values(array_filter($missing, fn ($u) => $u > $folder->last_uid));
        $older = array_reverse(array_values(array_filter($missing, fn ($u) => $u <= $folder->last_uid)));
        $take = array_slice($freshUids, 0, max(0, $budget));
        $takeOlder = array_slice($older, 0, max(0, $budget - count($take)));
        $added = 0;
        $pushable = ! $firstRead && $folder->special_use === 'inbox';
        foreach ([[$take, true], [$takeOlder, false]] as [$list, $isFresh]) {
            foreach (array_chunk($list, (int) config('mailbox.batch', 40)) as $chunk) {
                foreach ($session->fetch($chunk) as $uid => $row) {
                    [$status, $message] = $this->ingest($account, $folder, $uid, $row['raw'], $row['flags']);
                    $dirty[] = $message->mail_thread_id;
                    if ($status === 'added') {
                        $added++;
                        // The site's own form mail that the server filed in Junk goes back to the inbox (JunkRescue),
                        // and is pushed like new inbox mail: it is a lead that would otherwise go unseen.
                        $rescued = $folder->special_use === 'junk' && JunkRescue::enabled() && JunkRescue::rescue($message, $row['raw']);
                        if ($isFresh && ($pushable || ($rescued && ! $firstRead)) && ! $message->outbound && ! $message->automatic && ! $message->monitor_test) {
                            $fresh[] = $message;
                        }
                    }
                }
                $budget -= count($chunk);
            }
        }

        $dirty = array_merge($dirty, $this->flags($folder, $session, array_values(array_intersect(array_keys($known), $uids))));

        $allFresh = count($take) === count($freshUids);
        $lastUid = $firstRead || $allFresh ? max([$folder->last_uid, ...($uids ?: [0])]) : max([$folder->last_uid, ...($take ?: [0])]);
        $folder->forceFill([
            'uidvalidity' => $info['uidvalidity'],
            'last_uid' => $lastUid,
            'backfill_done' => count($takeOlder) === count($older),
            'synced_at' => now(),
        ])->save();
        Threads::refresh($dirty);

        return $added;
    }

    /** Stores one message, or adds this folder to a message already stored. @return array{0: string, 1: MailMessage} */
    private function ingest(MailAccount $account, MailFolder $folder, int $uid, string $raw, array $flags): array
    {
        $p = Mime::parse($raw);

        return DB::transaction(function () use ($account, $folder, $uid, $raw, $flags, $p) {
            $existing = MailMessage::where('mail_account_id', $account->id)->where('message_key', $p['key'])->first();
            if ($existing !== null) {
                MailLocation::where('mail_message_id', $existing->id)->where('mail_folder_id', $folder->id)->whereNull('uid')->delete();
                MailLocation::firstOrCreate(['mail_folder_id' => $folder->id, 'uid' => $uid], ['mail_message_id' => $existing->id]);
                // A move made here has reached the server once the message is found in its new folder.
                if ($existing->isPending() && ! MailLocation::where('mail_message_id', $existing->id)->whereNull('uid')->exists()
                    && ! MailAction::where('mail_message_id', $existing->id)->where('status', 'pending')->exists()) {
                    $existing->pending_until = null;
                }
                if (! $existing->isPending()) {
                    $existing->forceFill(self::flagValues($flags))->save();
                }

                return ['linked', $existing];
            }

            $thread = Threads::place($account, $p['key'], $p['references']);
            $clean = $p['html'] !== null ? Sanitizer::clean($p['html'], $p['attachments']) : ['html' => null, 'remote_images' => 0];
            $own = strtolower($account->email_address);
            $sent = $p['sent_at'];
            $message = MailMessage::create([
                'mail_account_id' => $account->id,
                'mail_thread_id' => $thread->id,
                'message_key' => $p['key'],
                'in_reply_to' => $p['in_reply_to'],
                'from_name' => $p['from']['name'],
                'from_address' => $p['from']['address'],
                'to_list' => $p['to'],
                'cc_list' => $p['cc'],
                'bcc_list' => $p['bcc'],
                'reply_to_list' => $p['reply_to'],
                'subject' => $p['subject'],
                'snippet' => Mime::snippet($p['text']),
                'sent_at' => $sent,
                'received_at' => $sent !== null && $sent->lte(now()->addDay()) ? $sent : now(),
                'body_text' => $p['text'],
                'body_html' => $clean['html'],
                'remote_images' => $clean['remote_images'],
                'outbound' => $p['from']['address'] === $own,
                'automatic' => $p['automatic'],
                'monitor_test' => self::isMonitorTest($p['subject'].' '.$p['text']),
                'has_attachments' => collect($p['attachments'])->contains(fn ($a) => ! $a['inline']),
                'size_bytes' => strlen($raw),
                ...self::flagValues($flags),
            ]);
            foreach ($p['references'] as $ref) {
                DB::table('mail_refs')->insert(['mail_account_id' => $account->id, 'mail_message_id' => $message->id, 'ref_key' => $ref]);
            }
            foreach ($p['attachments'] as $a) {
                MailAttachment::create([
                    'mail_message_id' => $message->id, 'part' => $a['part'], 'filename' => $a['filename'],
                    'content_type' => $a['content_type'], 'size_bytes' => $a['size_bytes'], 'inline' => $a['inline'],
                ]);
            }
            MailLocation::create(['mail_message_id' => $message->id, 'mail_folder_id' => $folder->id, 'uid' => $uid]);

            return ['added', $message];
        });
    }

    /** Takes read/flag changes made on the server. @return list<int> conversations that changed */
    private function flags(MailFolder $folder, MailSession $session, array $uids): array
    {
        if ($uids === []) {
            return [];
        }
        $server = $session->flags($uids);
        $byUid = MailLocation::where('mail_folder_id', $folder->id)->whereIn('uid', array_keys($server))->pluck('mail_message_id', 'uid')->all();
        $messages = MailMessage::whereIn('id', array_values($byUid))->get()->keyBy('id');
        $dirty = [];
        foreach ($byUid as $uid => $id) {
            $m = $messages[$id] ?? null;
            if ($m === null || $m->isPending()) {
                continue;
            }
            $m->forceFill(self::flagValues($server[$uid]));
            if ($m->isDirty()) {
                $m->save();
                $dirty[] = $m->mail_thread_id;
            }
        }

        return $dirty;
    }

    /** Messages no longer in any folder go, with their conversations if empty. */
    private function tidy(MailAccount $account): void
    {
        MailLocation::whereNull('uid')->where('updated_at', '<', now()->subMinutes(15))
            ->whereIn('mail_folder_id', MailFolder::where('mail_account_id', $account->id)->select('id'))->delete();
        $orphans = MailMessage::where('mail_account_id', $account->id)
            ->whereDoesntHave('locations')
            ->where(fn ($q) => $q->whereNull('pending_until')->orWhere('pending_until', '<', now()))
            ->get(['id', 'mail_thread_id']);
        if ($orphans->isNotEmpty()) {
            MailMessage::whereIn('id', $orphans->pluck('id'))->delete();
            Threads::refresh($orphans->pluck('mail_thread_id')->all());
        }
    }

    private function failed(MailAccount $account, string $message, bool $waitForFix): void
    {
        $failures = $account->failures + 1;
        $account->forceFill([
            'status' => 'error',
            'failures' => min($failures, 1000),
            'last_error' => mb_substr($message, 0, 500),
            'last_error_at' => now(),
            // A refused password or a key problem waits until someone fixes the settings.
            'next_sync_at' => $waitForFix ? null : now()->addMinutes(self::BACKOFF[min($failures, count(self::BACKOFF)) - 1]),
        ])->save();
    }

    /** @return array{seen: bool, flagged: bool, answered: bool, draft: bool} */
    public static function flagValues(array $flags): array
    {
        $lower = array_map('strtolower', $flags);
        $out = [];
        foreach (self::FLAG_MAP as $field => $flag) {
            $out[$field] = in_array(strtolower($flag), $lower, true);
        }

        return $out;
    }

    /** The weekly contact-form test's mail (Client Site Monitor), kept out of the inbox. */
    public static function isMonitorTest(string $text): bool
    {
        return stripos($text, 'site monitor test') !== false
            || (preg_match('/\bSM-[0-9A-F]{8}\b/', $text) === 1 && stripos($text, 'monitor') !== false);
    }
}
