<?php

namespace Tests\Feature;

use App\Mailbox\Accounts;
use App\Mailbox\ActionRefused;
use App\Mailbox\Actions;
use App\Mailbox\JunkRescue;
use App\Mailbox\Provider\DevMailbox;
use App\Mailbox\Provider\FakeProvider;
use App\Mailbox\Provider\MailProvider;
use App\Mailbox\Reader;
use App\Mailbox\Syncer;
use App\Models\MailAccount;
use App\Models\MailAttachment;
use App\Models\MailMessage;
use App\Models\MailThread;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/**
 * The mail module against the in-memory mail server: reading, threading,
 * two-way changes, pushes, and the admin pages.
 */
class MailboxTest extends TestCase
{
    use RefreshDatabase;

    protected FakeProvider $fake;

    protected array $server = ['host' => 'imap.example.com', 'port' => 993, 'security' => 'ssl', 'username' => 'info@pastatrade101.example.test'];

    protected function setUp(): void
    {
        parent::setUp();
        FakeProvider::reset();
        $this->fake = new FakeProvider;
        $this->app->instance(MailProvider::class, $this->fake);
        config([
            'mailbox.secret_key' => base64_encode(random_bytes(32)),
            'mailbox.sync' => 'on',
            'mailbox.connect' => ['url' => 'https://connect.test', 'key' => 'connect-key'],
        ]);
        Http::preventStrayRequests();
        Http::fake(['connect.test/*' => Http::response(['success' => true, 'data' => ['devices' => 1, 'sent' => 1, 'pruned' => 0]])]);
    }

    protected function account(array $over = []): MailAccount
    {
        return app(Accounts::class)->create([
            'display_name' => 'Pastatrade101', 'email_address' => 'info@pastatrade101.example.test', 'username' => $this->server['username'],
            'password' => 'right-password', 'imap_host' => 'imap.example.com', 'imap_port' => 993, 'imap_security' => 'ssl', 'sync_days' => 90,
            ...$over,
        ]);
    }

    protected function deliver(array $o, string $folder = 'INBOX', array $flags = []): int
    {
        return $this->fake->deliver($this->server, DevMailbox::message($o + ['date' => time() - 60]), $folder, $flags);
    }

    protected function sync(MailAccount $a): array
    {
        $a->refresh()->forceFill(['next_sync_at' => now()->subSecond()])->save();

        return app(Syncer::class)->sync($a->refresh());
    }

    protected function pushes(): array
    {
        return collect(Http::recorded())->map(fn ($r) => $r[0])->filter(fn (Request $r) => str_contains($r->url(), '/site-app/push'))->values()->all();
    }

    public function test_a_mailbox_is_read_into_conversations_without_doubles_and_the_first_read_pushes_nothing(): void
    {
        $this->deliver(['id' => 'root@example.test', 'from' => 'Amina <amina@example.test>', 'subject' => 'Quote please', 'text' => 'Hello'], 'INBOX', ['\\Seen']);
        // A reply that arrives before its parent, and a sibling reply.
        $this->deliver(['id' => 'r2@example.test', 'from' => 'Amina <amina@example.test>', 'subject' => 'Re: Quote please', 'in_reply_to' => 'r1@example.test', 'references' => 'root@example.test r1@example.test', 'text' => 'Thursday works']);
        $this->deliver(['id' => 'r1@example.test', 'from' => 'Pastatrade101 <info@pastatrade101.example.test>', 'to' => 'amina@example.test', 'subject' => 'Re: Quote please', 'in_reply_to' => 'root@example.test', 'text' => 'USD 900'], 'INBOX.Sent', ['\\Seen']);
        $this->deliver(['id' => 'test@goldfinch.example.test', 'from' => 'Goldfinch <hello@goldfinch.example.test>', 'subject' => 'We got your message: SITE MONITOR TEST – please ignore (SM-1A2B3C4D)', 'text' => 'Thanks']);
        $this->deliver(['id' => 'inv@example.test', 'from' => 'Billing <billing@example.test>', 'subject' => 'Invoice', 'text' => 'Attached', 'attach' => ['invoice.pdf' => '%PDF-1.4 bytes']]);
        $a = $this->account();

        $r = $this->sync($a);

        $this->assertNull($r['error']);
        $this->assertSame(5, $r['added']);
        $this->assertSame('connected', $a->refresh()->status);
        $this->assertSame(['archive', 'drafts', 'inbox', 'junk', 'sent', 'trash'], $a->folders()->pluck('special_use')->sort()->values()->all());
        $thread = MailThread::where('subject', 'Quote please')->sole();
        $this->assertSame(3, $thread->message_count);
        $this->assertSame(1, $thread->unread_count, 'only the unread inbound reply');
        $this->assertSame(['Amina'], $thread->participants, 'one entry per person, by name');
        $this->assertSame('test', MailThread::where('subject', 'like', '%SITE MONITOR TEST%')->sole()->kind);
        $this->assertTrue(MailMessage::where('message_key', 'r1@example.test')->sole()->outbound);
        $this->assertSame([], $this->pushes(), 'connecting a mailbox pushes nothing');

        $this->assertSame(0, $this->sync($a)['added'], 'a second pass stores nothing twice');
        $this->assertSame(5, MailMessage::count());

        $reader = app(Reader::class);
        $inbox = $reader->threads(['box' => 'inbox']);
        $this->assertSame(['Invoice', 'Quote please'], array_column($inbox['threads'], 'subject'), 'test mail stays out of the inbox');
        $this->assertSame(1, count($reader->threads(['box' => 'tests'])['threads']));
        $this->assertSame(['Invoice'], array_column($reader->threads(['box' => 'inbox', 'q' => 'invoice.pdf'])['threads'], 'subject'), 'search finds attachment names');
        $this->assertSame(['Quote please'], array_column($reader->threads(['box' => 'inbox', 'q' => 'thursday'])['threads'], 'subject'), 'search finds words in the text');
        $overview = $reader->overview();
        $this->assertSame(2, $overview['accounts'][0]['unread']);
        $this->assertFalse($overview['accounts'][0]['can_send']);
        $this->assertSame(1, $overview['tests']);
        $this->assertSame(1, Reader::unreadCount() >= 1 ? 1 : 0);

        $file = $reader->attachment(MailAttachment::where('filename', 'invoice.pdf')->sole());
        $this->assertSame('%PDF-1.4 bytes', $file['bytes']);
    }

    public function test_new_inbox_mail_pushes_sender_and_subject_only_and_more_than_five_become_one(): void
    {
        $this->deliver(['id' => 'old@example.test', 'subject' => 'Old', 'text' => 'x']);
        $a = $this->account();
        $this->sync($a);
        User::factory()->admin()->create();

        $this->deliver(['id' => 'new1@example.test', 'from' => 'Neema <neema@example.test>', 'subject' => 'New logo', 'text' => 'The secret body text']);
        $this->deliver(['id' => 'auto@example.test', 'from' => 'Robot <robot@example.test>', 'subject' => 'Auto', 'text' => 'x', 'auto' => true]);
        $this->deliver(['id' => 'mine@example.test', 'from' => 'Me <info@pastatrade101.example.test>', 'subject' => 'Mine', 'text' => 'x']);
        $this->deliver(['id' => 'junk@example.test', 'from' => 'Spam <spam@example.test>', 'subject' => 'Prize', 'text' => 'x'], 'INBOX.Junk');
        $this->sync($a);

        $pushes = $this->pushes();
        $this->assertCount(1, $pushes);
        $body = $pushes[0]->data();
        $this->assertSame('mail', $body['topic']);
        $this->assertSame('Neema', $body['title']);
        $this->assertSame('New logo', $body['body']);
        $this->assertSame('mail_thread', $body['target']['type']);
        $this->assertStringNotContainsString('secret body', json_encode($body));
        $this->assertTrue($pushes[0]->hasHeader('Idempotency-Key'));

        foreach (range(1, 6) as $i) {
            $this->deliver(['id' => "b{$i}@example.test", 'from' => "P{$i} <p{$i}@example.test>", 'subject' => "Batch {$i}", 'text' => 'x']);
        }
        $this->sync($a);
        $pushes = $this->pushes();
        $this->assertCount(2, $pushes);
        $this->assertSame('6 new emails', $pushes[1]->data()['title']);
        $this->assertSame('mail_inbox', $pushes[1]->data()['target']['type']);
    }

    public function test_changes_go_both_ways_and_a_change_here_is_not_undone_before_it_is_written(): void
    {
        $uid = $this->deliver(['id' => 'm@example.test', 'from' => 'A <a@example.test>', 'subject' => 'Hello', 'text' => 'x']);
        $a = $this->account();
        $this->sync($a);
        $m = MailMessage::sole();
        $this->assertFalse($m->seen);

        // Read in webmail: comes back on the next pass.
        $session = $this->fake->connect($this->server, 'pw');
        $session->open('INBOX', true);
        $session->store([$uid], ['\\Seen'], true);
        $this->sync($a);
        $this->assertTrue($m->refresh()->seen);

        // Unread and flagged here: shown at once, still unread although the server says read, then written.
        Actions::apply(MailMessage::whereKey($m->id)->get(), 'unread');
        Actions::apply(MailMessage::whereKey($m->id)->get(), 'flag');
        $this->assertFalse($m->refresh()->seen);
        $this->assertSame(['\\Seen'], $this->fake->messages($this->server, 'INBOX')[$uid]['flags']);
        $this->sync($a);
        $this->assertSame(['\\Flagged'], array_values($this->fake->messages($this->server, 'INBOX')[$uid]['flags']));
        $this->assertFalse($m->refresh()->seen);
        $this->assertTrue($m->flagged);
        $this->assertNull($m->pending_until);
    }

    public function test_archive_trash_and_delete_happen_on_the_server(): void
    {
        $this->deliver(['id' => 'm@example.test', 'from' => 'A <a@example.test>', 'subject' => 'Hello', 'text' => 'x']);
        $a = $this->account();
        $this->sync($a);
        $messages = fn () => MailMessage::where('message_key', 'm@example.test')->get();

        Actions::apply($messages(), 'archive');
        $this->assertSame([], app(Reader::class)->threads(['box' => 'inbox'])['threads'], 'gone from the inbox at once');
        $this->sync($a);
        $this->assertCount(0, $this->fake->messages($this->server, 'INBOX'));
        $this->assertCount(1, $this->fake->messages($this->server, 'INBOX.Archive'));
        $this->assertSame(['archive'], $messages()->first()->folders()->pluck('special_use')->all());
        $this->assertNull($messages()->first()->pending_until);

        try {
            Actions::apply($messages(), 'delete');
            $this->fail('deleted outside Trash');
        } catch (ActionRefused $e) {
            $this->assertSame('not_in_trash', $e->reason);
        }

        Actions::apply($messages(), 'trash');
        $this->sync($a);
        $this->assertCount(1, $this->fake->messages($this->server, 'INBOX.Trash'));
        Actions::apply($messages(), 'delete');
        $this->assertCount(0, $messages());
        $this->sync($a);
        $this->assertCount(0, $this->fake->messages($this->server, 'INBOX.Trash'));
        $this->assertSame(0, MailThread::count());
    }

    public function test_mail_deleted_on_the_server_leaves_and_a_renumbered_folder_is_read_again_without_doubles(): void
    {
        $uid = $this->deliver(['id' => 'a@example.test', 'subject' => 'A', 'text' => 'x']);
        $this->deliver(['id' => 'b@example.test', 'subject' => 'B', 'text' => 'x']);
        $a = $this->account();
        $this->sync($a);
        $this->assertSame(2, MailMessage::count());

        $session = $this->fake->connect($this->server, 'pw');
        $session->open('INBOX', true);
        $session->expunge([$uid]);
        $this->sync($a);
        $this->assertSame(['b@example.test'], MailMessage::pluck('message_key')->all());

        $this->fake->renumber($this->server, 'INBOX');
        $this->sync($a);
        $this->assertSame(1, MailMessage::count());
        $this->assertSame(1, MailMessage::sole()->locations()->count());
    }

    public function test_a_refused_password_waits_for_new_settings_and_says_so_plainly(): void
    {
        $a = $this->account(['password' => 'wrong']);
        $r = $this->sync($a);

        $a->refresh();
        $this->assertSame('error', $a->status);
        $this->assertSame('The server refused the username or password.', $a->last_error);
        $this->assertNull($a->next_sync_at, 'not retried until fixed');
        $this->assertSame(['accounts' => 0, 'added' => 0, 'errors' => 0], app(Syncer::class)->runDue());

        app(Accounts::class)->update($a, [...$a->only(['display_name', 'email_address', 'username', 'imap_host', 'imap_port', 'imap_security', 'sync_days']), 'password' => 'right']);
        $this->assertSame(1, app(Syncer::class)->runDue()['accounts']);
        $this->assertSame('connected', $a->refresh()->status);
    }

    public function test_the_admin_connects_reads_and_removes_a_mailbox_and_the_password_never_comes_back(): void
    {
        $this->deliver(['id' => 'q@example.test', 'from' => 'Amina <amina@example.test>', 'subject' => 'Website quote', 'text' => 'Hello', 'attach' => ['brief.pdf' => '%PDF brief']]);
        $admin = User::factory()->admin()->create();

        $this->get('/admin/mail')->assertRedirect(route('admin.login'));
        $this->actingAs(User::factory()->create())->get('/admin/mail/accounts')->assertNotFound();

        $this->actingAs($admin)->get('/admin/mail/accounts')->assertOk()
            ->assertInertia(fn (Assert $p) => $p->component('Admin/Mail/Accounts')->where('setup.configured', true)->has('accounts', 0));

        $form = ['display_name' => 'Pastatrade101', 'email_address' => 'info@pastatrade101.example.test', 'username' => $this->server['username'],
            'password' => 'Very-Secret-9', 'imap_host' => 'imap.example.com', 'imap_port' => 993, 'imap_security' => 'ssl', 'sync_days' => 90];
        $this->actingAs($admin)->post('/admin/mail/accounts/test', [...$form, 'password' => 'wrong'])->assertSessionHas('mail_test.receiving.ok', false);
        $this->actingAs($admin)->post('/admin/mail/accounts', [...$form, 'imap_host' => '10.0.0.1'])->assertSessionHasErrors('imap_host');
        $this->actingAs($admin)->post('/admin/mail/accounts', [...$form, 'imap_port' => 25])->assertSessionHasErrors('imap_port');
        $this->actingAs($admin)->post('/admin/mail/accounts', $form)->assertRedirect(route('admin.mail.accounts.index'));

        $account = MailAccount::sole();
        $this->assertStringNotContainsString('Very-Secret', (string) $account->getRawOriginal('secret'));
        $page = $this->actingAs($admin)->get('/admin/mail/accounts')->assertOk();
        $this->assertStringNotContainsString('Very-Secret', $page->getContent());
        $this->assertStringNotContainsString('"secret"', $page->getContent());

        // Editing with an empty password keeps the stored one; Test connection uses it.
        $this->actingAs($admin)->post('/admin/mail/accounts/test', [...$form, 'password' => '', 'account_id' => $account->id])->assertSessionHas('mail_test.receiving.ok', true);

        $this->sync($account);
        $thread = MailThread::sole();
        $this->actingAs($admin)->get('/admin/mail')->assertOk()
            ->assertInertia(fn (Assert $p) => $p->component('Admin/Mail/Inbox')->has('list.threads', 1)->where('list.threads.0.subject', 'Website quote')->where('admin.mail_unread', 1));
        $this->actingAs($admin)->get('/admin/mail?thread='.$thread->id)->assertOk()
            ->assertInertia(fn (Assert $p) => $p->where('thread.thread.messages.0.body_text', 'Hello')->where('thread.can_send', false));
        $this->assertTrue(MailMessage::sole()->seen, 'opening a conversation marks it read');

        $att = MailAttachment::sole();
        $download = $this->actingAs($admin)->get("/admin/mail/attachments/{$att->id}")->assertOk();
        $this->assertSame('%PDF brief', $download->getContent());
        $this->assertSame('application/octet-stream', $download->headers->get('Content-Type'));
        $this->assertSame('application/pdf', $download->headers->get('X-Content-Type'));

        $this->actingAs($admin)->post('/admin/mail/actions', ['action' => 'trash', 'thread_ids' => [$thread->id]])->assertSessionHas('notice');
        $this->actingAs($admin)->delete("/admin/mail/accounts/{$account->id}")->assertRedirect(route('admin.mail.accounts.index'));
        $this->assertSame(0, MailAccount::count());
        $this->assertSame(0, MailMessage::count());
        $this->assertCount(1, $this->fake->messages($this->server, 'INBOX'), 'removing deletes only the portal copy');
    }

    public function test_without_a_key_no_mailbox_can_be_connected(): void
    {
        config(['mailbox.secret_key' => null]);
        $admin = User::factory()->admin()->create();

        $this->actingAs($admin)->get('/admin/mail/accounts')
            ->assertInertia(fn (Assert $p) => $p->where('setup.configured', false)->where('setup.problem', 'MAILBOX_SECRET_KEY is not set on the server.'));
        $this->actingAs($admin)->post('/admin/mail/accounts', ['display_name' => 'X', 'email_address' => 'x@example.test', 'username' => 'x@example.test', 'password' => 'pw',
            'imap_host' => 'imap.example.com', 'imap_port' => 993, 'imap_security' => 'ssl'])->assertSessionHasErrors('password');
        $this->assertSame(0, MailAccount::count());
    }

    // The site's own form mail out of Junk --------------------------------------

    /** A form email as the mail server stores it: its Authentication-Results on top. */
    protected function formMail(string $id, string $results, string $from = 'Pastatrade101 website <quotes@pastatrade101.example.test>', string $extra = ''): string
    {
        return "Authentication-Results: {$results}\r\n".$extra.DevMailbox::message(['id' => $id, 'from' => $from, 'subject' => "Quote request · Safari company: {$id}", 'text' => 'Name: Asha', 'date' => time() - 60]);
    }

    protected function rescueOn(): void
    {
        config(['mailbox.rescue_from' => 'quotes@pastatrade101.example.test, other@pastatrade101.example.test', 'mailbox.rescue_servers' => 'mx.example.test']);
    }

    public function test_the_sites_own_form_mail_leaves_junk_only_when_the_receiving_server_vouches_for_it(): void
    {
        $this->rescueOn();
        $a = $this->account();
        $this->sync($a);
        User::factory()->admin()->create();
        $pass = 'smtpin20.mx.example.test; dkim=pass header.d=pastatrade101.example.test header.s=resend header.b=abc; dkim=pass header.d=amazonses.example header.s=x; dmarc=pass (policy=none) header.from=pastatrade101.example.test; spf=pass (smtpin20.mx.example.test: domain of bounce@send.pastatrade101.example.test designates 192.0.2.1 as permitted sender) smtp.mailfrom=send.pastatrade101.example.test';
        $junk = [
            // genuine: DKIM and DMARC pass for the sender's domain, from our mail server
            'genuine@x' => $this->formMail('genuine@x', $pass),
            // DMARC alone is enough
            'dmarc@x' => $this->formMail('dmarc@x', 'smtpin9.mx.example.test; dkim=none; dmarc=pass header.from=pastatrade101.example.test'),
            // forged From: the server says it failed; a "pass" lower down came with the message
            'forged@x' => $this->formMail('forged@x', 'smtpin9.mx.example.test; dkim=none; dmarc=fail (p=none) header.from=pastatrade101.example.test', extra: "Authentication-Results: smtpin9.mx.example.test; dkim=pass header.d=pastatrade101.example.test\r\n"),
            // a "pass" written by some other server
            'elsewhere@x' => $this->formMail('elsewhere@x', 'mx.attacker.test; dkim=pass header.d=pastatrade101.example.test; dmarc=pass header.from=pastatrade101.example.test'),
            // signed, but by another domain only (the sending service), and the domain hidden in a comment
            'other-domain@x' => $this->formMail('other-domain@x', 'smtpin9.mx.example.test; dkim=pass (header.d=pastatrade101.example.test) header.d=amazonses.example; dmarc=fail header.from=pastatrade101.example.test'),
            // genuine, but from a sender not in the list
            'stranger@x' => $this->formMail('stranger@x', 'smtpin9.mx.example.test; dkim=pass header.d=example.test; dmarc=pass header.from=example.test', 'Shop <deals@example.test>'),
        ];
        foreach ($junk as $raw) {
            $this->fake->deliver($this->server, $raw, 'INBOX.Junk');
        }
        $this->sync($a);

        $folderOf = fn (string $id) => MailMessage::where('message_key', $id)->with('locations.folder')->firstOrFail()->locations->map(fn ($l) => $l->folder->special_use)->all();
        $this->assertSame(['inbox'], $folderOf('genuine@x'));
        $this->assertSame(['inbox'], $folderOf('dmarc@x'));
        foreach (['forged@x', 'elsewhere@x', 'other-domain@x', 'stranger@x'] as $id) {
            $this->assertSame(['junk'], $folderOf($id), "{$id} stays in Junk");
        }
        // A lead that would have gone unseen is pushed like new inbox mail.
        $this->assertSame(['Pastatrade101 website', 'Pastatrade101 website'], collect($this->pushes())->map(fn ($r) => $r->data()['title'])->all());

        // The next pass writes the move: on the server it is in the inbox, once, and Junk keeps the rest.
        $this->sync($a);
        $inbox = collect($this->fake->messages($this->server, 'INBOX'))->pluck('raw')->filter(fn ($r) => str_contains($r, 'Quote request'))->values();
        $this->assertCount(2, $inbox);
        $this->assertCount(4, $this->fake->messages($this->server, 'INBOX.Junk'));
        $this->sync($a);
        $this->assertSame(['inbox'], $folderOf('genuine@x'));
        $this->assertSame(2, MailMessage::where('subject', 'like', 'Quote request%')->whereHas('locations', fn ($q) => $q->whereNotNull('uid')->whereHas('folder', fn ($f) => $f->where('special_use', 'inbox')))->count());

        // A form email the person puts in Junk themselves stays there.
        Actions::apply(MailMessage::where('message_key', 'genuine@x')->get(), 'spam');
        $this->sync($a);
        $this->sync($a);
        $this->assertSame(['junk'], $folderOf('genuine@x'));
    }

    public function test_rescue_is_off_without_senders_and_the_command_catches_up_on_mail_already_in_junk(): void
    {
        $a = $this->account();
        $this->sync($a);
        $this->fake->deliver($this->server, $this->formMail('waiting@x', 'smtpin9.mx.example.test; dkim=pass header.d=pastatrade101.example.test'), 'INBOX.Junk');
        $this->fake->deliver($this->server, $this->formMail('fake@x', 'smtpin9.mx.example.test; dkim=fail header.d=pastatrade101.example.test'), 'INBOX.Junk');
        $this->sync($a);
        $this->assertCount(2, $this->fake->messages($this->server, 'INBOX.Junk'), 'off: nothing moves');
        $this->artisan('mail:rescue-junk')->expectsOutputToContain('off')->assertSuccessful();

        $this->rescueOn();
        $this->artisan('mail:rescue-junk')->expectsOutput('mail rescue: found=2 moved=1 kept=1')->assertSuccessful();
        $this->sync($a);
        $this->assertCount(1, $this->fake->messages($this->server, 'INBOX.Junk'));
        $this->assertStringContainsString('fake@x', collect($this->fake->messages($this->server, 'INBOX.Junk'))->first()['raw']);
        $this->assertTrue(collect($this->fake->messages($this->server, 'INBOX'))->contains(fn ($m) => str_contains($m['raw'], 'waiting@x')));
        // Reading them again marked nothing read.
        $this->assertFalse(MailMessage::where('message_key', 'waiting@x')->firstOrFail()->seen);
    }

    public function test_the_authentication_check_reads_only_the_servers_own_header(): void
    {
        config(['mailbox.rescue_servers' => 'hostinger.io']);
        $real = "Return-Path: <b@send.pastatrade101.example.test>\r\nAuthentication-Results: fr-int-smtpin20.hostinger.io;\r\n dkim=pass header.d=pastatrade101.example.test header.s=resend;\r\n dmarc=pass (policy=none) header.from=pastatrade101.example.test\r\nFrom: quotes@pastatrade101.example.test\r\n\r\nAuthentication-Results: x\r\n";
        $this->assertTrue(JunkRescue::authentic($real, 'quotes@pastatrade101.example.test'), 'folded header from the real server');
        $this->assertFalse(JunkRescue::authentic($real, 'quotes@other.example.test'), 'another domain');
        $this->assertFalse(JunkRescue::authentic(str_replace('hostinger.io', 'hostinger.io.evil.test', $real), 'quotes@pastatrade101.example.test'), 'a look-alike server name');
        $this->assertFalse(JunkRescue::authentic("From: quotes@pastatrade101.example.test\r\n\r\nAuthentication-Results: mx.hostinger.io; dkim=pass header.d=pastatrade101.example.test\r\n", 'quotes@pastatrade101.example.test'), 'only in the body');
        $this->assertFalse(JunkRescue::authentic("Authentication-Results: mx.hostinger.io; dkim=pass header.d=sub.pastatrade101.example.test\r\n\r\n", 'quotes@pastatrade101.example.test'), 'a subdomain is not the domain');
    }
}
