<?php

namespace App\Http\Controllers\Admin;

use App\Http\Controllers\Controller;
use App\Mailbox\Accounts;
use App\Mailbox\Hosts;
use App\Mailbox\Idler;
use App\Mailbox\Push;
use App\Mailbox\Reader;
use App\Mailbox\Sealer;
use App\Mailbox\SealException;
use App\Mailbox\Syncer;
use App\Models\MailAccount;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Validation\Rule;
use Illuminate\Validation\ValidationException;
use Inertia\Inertia;
use Inertia\Response as InertiaResponse;

/**
 * Admin → Mail → Mailboxes: connect, change, pause and remove mailboxes. The
 * password is typed here, sealed on the server, and never shown again.
 */
class MailAccountController extends Controller
{
    public function index(Sealer $sealer, Push $push): InertiaResponse
    {
        $accounts = MailAccount::withCount(['folders', 'messages'])->orderByDesc('is_default')->orderBy('display_name')->get();
        $instant = Idler::status();

        return Inertia::render('Admin/Mail/Accounts', [
            'accounts' => $accounts->map(fn (MailAccount $a) => [
                ...Reader::account($a),
                'last_error' => $a->last_error,
                'last_error_at' => Reader::iso($a->last_error_at),
                'next_sync_at' => Reader::iso($a->next_sync_at),
                'username' => $a->username,
                'imap_host' => $a->imap_host,
                'imap_port' => $a->imap_port,
                'imap_security' => $a->imap_security,
                'smtp_host' => $a->smtp_host,
                'smtp_port' => $a->smtp_port,
                'smtp_security' => $a->smtp_security,
                'sync_days' => $a->sync_days ?? 0,
                'has_password' => $a->secret !== null,
                'folders' => $a->folders_count,
                'messages' => $a->messages_count,
                // watching / reconnecting / waiting / unsupported / starting, or null when the watcher is not running
                'instant' => $instant[$a->id]['state'] ?? null,
                'instant_note' => $instant[$a->id]['note'] ?? null,
            ])->values(),
            'setup' => [
                'configured' => $sealer->ready(),
                'problem' => $sealer->problem(),
                'sync_on' => Syncer::enabled(),
                'idle_on' => Syncer::enabled() && (bool) config('mailbox.idle'),
                'every_minutes' => max(1, (int) config('mailbox.every_minutes', 2)),
                'push' => $push->configured(),
                'windows' => collect(Accounts::WINDOWS)->map(fn ($label, $days) => ['value' => $days, 'label' => $label])->values(),
                'presets' => collect(config('mailbox.presets'))->map(fn ($p, $key) => ['key' => $key, ...$p])->values(),
                'contact' => config('seo.contact.email'),
            ],
            'test' => session('mail_test'),
            'routes' => [
                'store' => route('admin.mail.accounts.store'),
                'test' => route('admin.mail.accounts.test'),
                'inbox' => route('admin.mail.index'),
            ],
        ]);
    }

    public function store(Request $request, Accounts $accounts): RedirectResponse
    {
        $v = $this->validated($request, null);
        try {
            $account = $accounts->create($v);
        } catch (SealException $e) {
            throw ValidationException::withMessages(['password' => $e->getMessage()]);
        }

        return redirect()->route('admin.mail.accounts.index')->with('notice', "Connected {$account->email_address}. The first mail shows within a minute or two.");
    }

    public function update(Request $request, MailAccount $account, Accounts $accounts): RedirectResponse
    {
        $v = $this->validated($request, $account);
        try {
            $accounts->update($account, $v);
        } catch (SealException $e) {
            throw ValidationException::withMessages(['password' => $e->getMessage()]);
        }

        return back()->with('notice', "Saved {$account->email_address}.");
    }

    public function test(Request $request, Accounts $accounts): RedirectResponse
    {
        $account = $request->filled('account_id') ? MailAccount::find($request->integer('account_id')) : null;
        $v = $this->validated($request, $account, forTest: true);

        return back()->with('mail_test', [...$accounts->test($v, $account), 'at' => now()->toIso8601String()]);
    }

    public function sync(MailAccount $account): RedirectResponse
    {
        if ($account->status !== 'paused' && $account->secret !== null) {
            $account->forceFill(['next_sync_at' => now(), 'status' => $account->status === 'error' ? 'pending' : $account->status])->save();
        }

        return back()->with('notice', "Checking {$account->email_address} now. New mail shows within a minute.");
    }

    public function pause(Request $request, MailAccount $account, Accounts $accounts): RedirectResponse
    {
        $paused = $request->boolean('paused');
        $accounts->pause($account, $paused);

        return back()->with('notice', $paused ? "Paused {$account->email_address}: it is not read until you resume it." : "Resumed {$account->email_address}.");
    }

    public function makeDefault(MailAccount $account, Accounts $accounts): RedirectResponse
    {
        $accounts->makeDefault($account);

        return back()->with('notice', "{$account->email_address} is now the main mailbox.");
    }

    public function destroy(MailAccount $account, Accounts $accounts): RedirectResponse
    {
        $address = $account->email_address;
        $accounts->remove($account);

        return redirect()->route('admin.mail.accounts.index')->with('notice', "Removed {$address} from the portal. Its mail is still on the mail server.");
    }

    /** @return array<string, mixed> */
    private function validated(Request $request, ?MailAccount $account, bool $forTest = false): array
    {
        $v = $request->validate([
            'display_name' => [$forTest ? 'nullable' : 'required', 'string', 'max:120'],
            'email_address' => [$forTest ? 'nullable' : 'required', 'email', 'max:254', Rule::unique('mail_accounts', 'email_address')->ignore($account?->id)],
            'username' => ['required', 'string', 'max:254'],
            'password' => [$account === null && ! $forTest ? 'required' : 'nullable', 'string', 'max:500'],
            'imap_host' => ['required', 'string', 'max:253'],
            'imap_port' => ['required', 'integer', Rule::in(Hosts::IMAP_PORTS)],
            'imap_security' => ['required', Rule::in(['ssl', 'starttls'])],
            // Sending (optional: without it the mailbox is read only).
            'smtp_host' => ['nullable', 'string', 'max:253'],
            'smtp_port' => ['nullable', 'required_with:smtp_host', 'integer', Rule::in(Hosts::SMTP_PORTS)],
            'smtp_security' => ['nullable', 'required_with:smtp_host', Rule::in(['ssl', 'starttls'])],
            'sync_days' => ['nullable', 'integer', Rule::in(array_keys(Accounts::WINDOWS))],
            'signature_text' => ['nullable', 'string', 'max:2000'],
        ], [
            'imap_port.in' => 'Use port 993 (SSL/TLS) or 143 (STARTTLS).',
            'smtp_port.in' => 'Use port 465 (SSL/TLS) or 587 (STARTTLS).',
            'email_address.unique' => 'This mailbox is already connected.',
        ]);
        if (($p = Hosts::problem((string) $v['imap_host'], (int) $v['imap_port'], Hosts::IMAP_PORTS)) !== null) {
            throw ValidationException::withMessages(['imap_host' => $p]);
        }
        if ((int) $v['imap_port'] === 143 && $v['imap_security'] !== 'starttls') {
            throw ValidationException::withMessages(['imap_security' => 'Port 143 needs STARTTLS. Unencrypted connections are not allowed.']);
        }
        if ((int) $v['imap_port'] === 993 && $v['imap_security'] !== 'ssl') {
            throw ValidationException::withMessages(['imap_security' => 'Port 993 uses SSL/TLS.']);
        }
        if (filled($v['smtp_host'] ?? null)) {
            if (($p = Hosts::problem((string) $v['smtp_host'], (int) $v['smtp_port'], Hosts::SMTP_PORTS)) !== null) {
                throw ValidationException::withMessages(['smtp_host' => $p]);
            }
            if ((int) $v['smtp_port'] === 587 && $v['smtp_security'] !== 'starttls') {
                throw ValidationException::withMessages(['smtp_security' => 'Port 587 needs STARTTLS. Unencrypted connections are not allowed.']);
            }
            if ((int) $v['smtp_port'] === 465 && $v['smtp_security'] !== 'ssl') {
                throw ValidationException::withMessages(['smtp_security' => 'Port 465 uses SSL/TLS.']);
            }
        }
        $v['display_name'] ??= '';
        $v['email_address'] ??= '';

        return $v;
    }
}
