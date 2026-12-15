<?php

namespace App\Mailbox;

use App\Models\MailAccount;
use Illuminate\Support\Facades\DB;

/**
 * Adding, changing and removing mailboxes (Admin → Mail → Mailboxes). The
 * password is sealed as soon as the row has an id and is never given back.
 * Removing a mailbox deletes only the portal's copy; the mail stays on the
 * server.
 */
final class Accounts
{
    public const WINDOWS = [30 => 'Last 30 days', 90 => 'Last 90 days', 365 => 'Last 12 months', 0 => 'Everything'];

    public function __construct(private readonly Sealer $sealer, private readonly Syncer $syncer) {}

    /** @param  array<string, mixed>  $v  validated form values */
    public function create(array $v): MailAccount
    {
        $this->mustSeal();

        return DB::transaction(function () use ($v) {
            $first = ! MailAccount::exists();
            $account = MailAccount::create([...self::fields($v), 'status' => 'pending', 'is_default' => $first, 'next_sync_at' => now()]);
            $account->forceFill(['secret' => $this->sealer->seal((string) $v['password'], $account->id)])->save();

            return $account;
        });
    }

    /** @param  array<string, mixed>  $v  validated form values; an empty password keeps the old one */
    public function update(MailAccount $account, array $v): MailAccount
    {
        $changes = self::fields($v);
        $serverChanged = $account->imap_host !== $changes['imap_host'] || $account->imap_port !== $changes['imap_port']
            || $account->imap_security !== $changes['imap_security'] || $account->username !== $changes['username'];
        $account->fill($changes);
        if (filled($v['password'] ?? null)) {
            $this->mustSeal();
            $account->secret = $this->sealer->seal((string) $v['password'], $account->id);
            $serverChanged = true;
        }
        if ($serverChanged || $account->isDirty('sync_days')) {
            // New settings: try again now, as a fresh start.
            $account->forceFill(['status' => $account->status === 'paused' ? 'paused' : 'pending', 'failures' => 0, 'next_sync_at' => now(), 'last_error' => null]);
        }
        $account->save();

        return $account;
    }

    public function pause(MailAccount $account, bool $paused): void
    {
        $account->forceFill($paused
            ? ['status' => 'paused', 'next_sync_at' => null]
            : ['status' => 'pending', 'failures' => 0, 'next_sync_at' => now()])->save();
    }

    public function makeDefault(MailAccount $account): void
    {
        DB::transaction(function () use ($account) {
            MailAccount::where('id', '!=', $account->id)->update(['is_default' => false]);
            $account->forceFill(['is_default' => true])->save();
        });
    }

    public function remove(MailAccount $account): void
    {
        DB::transaction(function () use ($account) {
            $wasDefault = $account->is_default;
            $account->delete();
            if ($wasDefault) {
                MailAccount::orderBy('id')->first()?->forceFill(['is_default' => true])->save();
            }
        });
    }

    /**
     * Tests settings before saving: the typed password, or the stored one when editing.
     *
     * @return array{receiving: array{ok: bool, kind: ?string, message: string}}
     */
    public function test(array $v, ?MailAccount $account = null): array
    {
        $password = (string) ($v['password'] ?? '');
        if ($password === '' && $account?->secret !== null) {
            try {
                $password = $this->sealer->open($account->secret, $account->id);
            } catch (SealException $e) {
                return ['receiving' => ['ok' => false, 'kind' => 'seal', 'message' => $e->getMessage()]];
            }
        }
        if ($password === '') {
            return ['receiving' => ['ok' => false, 'kind' => 'auth', 'message' => 'Type the password to test.']];
        }
        $f = self::fields($v);

        return ['receiving' => $this->syncer->test(['host' => $f['imap_host'], 'port' => $f['imap_port'], 'security' => $f['imap_security'], 'username' => $f['username']], $password)];
    }

    private function mustSeal(): void
    {
        if (! $this->sealer->ready()) {
            throw new SealException((string) $this->sealer->problem());
        }
    }

    private static function fields(array $v): array
    {
        $days = (int) ($v['sync_days'] ?? 90);

        return [
            'display_name' => trim((string) $v['display_name']),
            'email_address' => strtolower(trim((string) $v['email_address'])),
            'username' => trim((string) $v['username']),
            'imap_host' => strtolower(trim((string) $v['imap_host'])),
            'imap_port' => (int) $v['imap_port'],
            'imap_security' => $v['imap_security'] === 'starttls' ? 'starttls' : 'ssl',
            'sync_days' => $days > 0 ? $days : null,
            'signature_text' => filled($v['signature_text'] ?? null) ? trim((string) $v['signature_text']) : null,
        ];
    }
}
