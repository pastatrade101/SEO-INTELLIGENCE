<?php

namespace Tests\Feature;

use App\Mailbox\Accounts;
use App\Mailbox\Outbox;
use App\Mailbox\OutboxRefused;
use App\Mailbox\Provider\DevMailbox;
use App\Mailbox\Provider\FakeProvider;
use App\Mailbox\Provider\MailProvider;
use App\Mailbox\Syncer;
use App\Models\AppToken;
use App\Models\MailAccount;
use App\Models\MailAction;
use App\Models\MailMessage;
use App\Models\MailOutbox;
use App\Models\MailThread;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\UploadedFile;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Storage;
use Illuminate\Support\Str;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/**
 * Mail module step 2, against the pretend mail server (no real recipient is
 * ever written to): replying, the Sent copy, Undo send, retries, drafts,
 * attachments, and the admin and phone endpoints.
 */
class MailSendTest extends TestCase
{
    use RefreshDatabase;

    protected FakeProvider $fake;

    protected array $imap = ['host' => 'imap.example.com', 'port' => 993, 'security' => 'ssl', 'username' => 'info@pastatrade101.example.test'];

    protected array $smtp = ['host' => 'smtp.example.com', 'port' => 465, 'security' => 'ssl', 'username' => 'info@pastatrade101.example.test'];

    protected User $user;

    protected function setUp(): void
    {
        parent::setUp();
        FakeProvider::reset();
        $this->fake = new FakeProvider;
        $this->app->instance(MailProvider::class, $this->fake);
        config([
            'mailbox.secret_key' => base64_encode(random_bytes(32)),
            'mailbox.sync' => 'on',
            'mailbox.send' => true,
            'mailbox.undo_seconds' => 10,
            'mailbox.connect' => ['url' => 'https://connect.test', 'key' => null],
        ]);
        Storage::fake('local');
        Http::preventStrayRequests();
        $this->user = User::factory()->create(['is_admin' => true]);
    }

    protected function account(array $over = []): MailAccount
    {
        $a = app(Accounts::class)->create([
            'display_name' => 'Pastatrade101', 'email_address' => 'info@pastatrade101.example.test', 'username' => $this->imap['username'],
            'password' => 'right-password', 'imap_host' => 'imap.example.com', 'imap_port' => 993, 'imap_security' => 'ssl', 'sync_days' => 90,
            'smtp_host' => 'smtp.example.com', 'smtp_port' => 465, 'smtp_security' => 'ssl', 'signature_text' => "Pastory\nPastatrade101",
            ...$over,
        ]);
        app(Syncer::class)->sync($a);

        return $a->refresh();
    }

    /** A customer's message in the inbox, read into the portal. */
    protected function inquiry(MailAccount $a, array $o = []): MailMessage
    {
        $this->fake->deliver($this->imap, DevMailbox::message([
            'id' => 'q1@customer.example.test', 'from' => 'Amina Juma <amina@customer.example.test>', 'cc' => 'Juma <juma@customer.example.test>',
            'subject' => 'Website quote', 'text' => "Hello\nHow much is a site?", 'references' => 'root@customer.example.test', 'date' => time() - 120, ...$o,
        ]));
        $a->forceFill(['next_sync_at' => now()->subSecond()])->save();
        app(Syncer::class)->sync($a->refresh());

        return MailMessage::where('message_key', $o['id'] ?? 'q1@customer.example.test')->firstOrFail();
    }

    protected function compose(MailAccount $a, array $o = []): array
    {
        return [
            'account_id' => (string) $a->id, 'idempotency_key' => (string) Str::uuid(), 'mode' => 'new',
            'to' => [['name' => 'Amina Juma', 'address' => 'amina@customer.example.test']], 'cc' => [], 'bcc' => [],
            'subject' => 'Hello', 'body_text' => 'Hi Amina', ...$o,
        ];
    }

    protected function outbox(): Outbox
    {
        return app(Outbox::class);
    }

    protected function sent(): array
    {
        return $this->fake->sent($this->smtp);
    }

    protected function folder(string $path): array
    {
        return $this->fake->load(FakeProvider::key($this->imap))['folders'][$path]['messages'];
    }

    public function test_a_reply_waits_for_undo_then_goes_with_threading_headers_and_lands_in_sent_once(): void
    {
        $a = $this->account();
        $parent = $this->inquiry($a);
        [$row, $replay] = $this->outbox()->queue($this->compose($a, [
            'mode' => 'reply_all', 'reply_to_message_id' => (string) $parent->id, 'subject' => 'Re: Website quote',
            'cc' => [['name' => 'Juma', 'address' => 'juma@customer.example.test']],
            'bcc' => [['name' => '', 'address' => 'files@pastatrade101.example.test']],
            'body_text' => "Thanks Amina\n\n-- \nPastory\n\nOn Monday Amina wrote:\n> How much is a site?",
        ]), $this->user->id, 10);
        $this->assertFalse($replay);
        $this->assertSame('queued', $row->status);

        // Still inside the "Undo send" seconds: nothing goes.
        $this->assertSame(0, $this->outbox()->deliverDue()['sent']);
        $this->assertSame([], $this->sent());

        $this->travel(11)->seconds();
        $this->assertSame(1, $this->outbox()->deliverDue()['sent']);
        $row->refresh();
        $this->assertSame('sent', $row->status);
        $this->assertStringStartsWith('250', (string) $row->smtp_response);

        $out = $this->sent();
        $this->assertCount(1, $out);
        $this->assertEqualsCanonicalizing(['amina@customer.example.test', 'juma@customer.example.test', 'files@pastatrade101.example.test'], $out[0]['to']);
        $raw = $out[0]['raw'];
        $this->assertStringContainsString('In-Reply-To: <q1@customer.example.test>', $raw);
        $this->assertMatchesRegularExpression('/References: <root@customer\.example\.test>\s+<q1@customer\.example\.test>/', $raw);
        $this->assertStringContainsString('Message-ID: <'.$row->rfc_message_id.'>', $raw);
        $this->assertStringNotContainsString('files@pastatrade101', substr($raw, 0, (int) strpos($raw, "\r\n\r\n")), 'Bcc is never in the headers that go out');

        // The copy in Sent keeps the Bcc line, and the answered message is flagged.
        $copies = array_values($this->folder('INBOX.Sent'));
        $this->assertCount(1, $copies);
        $this->assertStringStartsWith('Bcc: files@pastatrade101.example.test', $copies[0]['raw']);
        $this->assertSame('saved', $row->copy_state);
        $this->assertTrue($parent->refresh()->answered);
        $this->assertSame(1, MailAction::where('action', 'answered')->count());

        // Shown in the conversation at once, and the server's copy is the same message when Sent is read.
        $mine = MailMessage::where('message_key', $row->rfc_message_id)->firstOrFail();
        $this->assertSame($parent->mail_thread_id, $mine->mail_thread_id);
        $this->assertTrue($mine->outbound);
        $this->assertSame(2, MailThread::find($parent->mail_thread_id)->message_count);
        $a->forceFill(['next_sync_at' => now()->subSecond()])->save();
        app(Syncer::class)->sync($a->refresh());
        $this->assertSame(1, MailMessage::where('message_key', $row->rfc_message_id)->count());
        $this->assertSame(1, $mine->locations()->whereNotNull('uid')->count());
        $flags = $this->folder('INBOX')[1]['flags'];
        $this->assertContains('\\Answered', $flags, 'the answered flag reached the server');
    }

    public function test_the_same_idempotency_key_is_one_message_and_undo_brings_it_back_as_a_draft(): void
    {
        $a = $this->account();
        $input = $this->compose($a);
        [$one] = $this->outbox()->queue($input, $this->user->id, 10);
        [$two, $replay] = $this->outbox()->queue($input, $this->user->id, 10);
        $this->assertTrue($replay);
        $this->assertSame($one->id, $two->id);
        $this->assertSame(1, MailOutbox::count());

        $this->outbox()->undo($one);
        $this->assertSame('draft', $one->refresh()->status);
        $this->travel(20)->seconds();
        $this->outbox()->deliverDue();
        $this->assertSame([], $this->sent(), 'an undone message never goes');

        // Sent again from the reopened composer (a new key, the draft's id).
        [$again] = $this->outbox()->queue($this->compose($a, ['draft_id' => (string) $one->id]), $this->user->id, 0);
        $this->assertSame($one->id, $again->id);
        $this->outbox()->deliverDue();
        $this->assertCount(1, $this->sent());
        $this->expectException(OutboxRefused::class);
        $this->outbox()->undo($again->refresh());
    }

    public function test_refused_later_and_cut_off_messages(): void
    {
        $a = $this->account();
        [$refused] = $this->outbox()->queue($this->compose($a, ['to' => [['address' => 'nobody@refuse.example.test']]]), $this->user->id);
        [$later] = $this->outbox()->queue($this->compose($a, ['to' => [['address' => 'someone@later.example.test']]]), $this->user->id);
        [$cut] = $this->outbox()->queue($this->compose($a, ['to' => [['address' => 'someone@cut.example.test']]]), $this->user->id);
        $this->outbox()->deliverDue();

        $refused->refresh();
        $this->assertSame('failed', $refused->status);
        $this->assertFalse($refused->maybe_sent);
        $this->assertStringContainsString('refused', $refused->error);

        $later->refresh();
        $this->assertSame('queued', $later->status, 'a temporary refusal waits and tries again');
        $this->assertEqualsWithDelta(now()->addMinute()->timestamp, $later->next_attempt_at->timestamp, 3);
        foreach ([1, 5, 20, 60] as $gap) {
            $this->travel($gap + 1)->minutes();
            $this->outbox()->deliverDue();
        }
        $this->assertSame('failed', $later->refresh()->status);
        $this->assertSame(5, $later->attempts);

        $cut->refresh();
        $this->assertSame('failed', $cut->status);
        $this->assertTrue($cut->maybe_sent);
        $this->assertStringContainsString('may or may not', $cut->error);
        try {
            $this->outbox()->retry($cut);
            $this->fail('a message that may have gone is not sent again without a yes');
        } catch (OutboxRefused $e) {
            $this->assertSame('maybe_sent', $e->reason);
        }
        $this->outbox()->retry($cut, true);
        $this->assertSame('queued', $cut->refresh()->status);
    }

    public function test_a_send_cut_off_by_a_crash_fails_as_maybe_sent(): void
    {
        $a = $this->account();
        [$row] = $this->outbox()->queue($this->compose($a), $this->user->id);
        $row->forceFill(['status' => 'sending', 'lease_until' => now()->subMinute(), 'attempts' => 1])->save();
        $this->outbox()->deliverDue();
        $row->refresh();
        $this->assertSame('failed', $row->status);
        $this->assertTrue($row->maybe_sent);
        $this->assertSame([], $this->sent());
    }

    public function test_drafts_are_kept_in_the_mailbox_drafts_folder_and_removed_when_sent(): void
    {
        $a = $this->account();
        $d = $this->outbox()->saveDraft($this->compose($a, ['to' => [], 'subject' => 'Plan', 'body_text' => 'First go']), $this->user->id);
        $this->outbox()->deliverDue();
        $drafts = array_values($this->folder('INBOX.Drafts'));
        $this->assertCount(1, $drafts);
        $this->assertContains('\\Draft', $drafts[0]['flags']);
        $this->assertStringContainsString('First go', $drafts[0]['raw']);
        $firstKey = $d->refresh()->draft_key;

        // Read into the portal, the copy points at the draft so it can be continued.
        $a->forceFill(['next_sync_at' => now()->subSecond()])->save();
        app(Syncer::class)->sync($a->refresh());
        $copy = MailMessage::where('message_key', $firstKey)->firstOrFail();
        $thread = $this->actingAs($this->user)->get(route('admin.mail.index', ['box' => 'drafts', 'thread' => $copy->mail_thread_id]));
        $thread->assertInertia(fn (Assert $p) => $p->where('thread.thread.messages.0.outbox_draft_id', (string) $d->id));

        $this->outbox()->saveDraft($this->compose($a, ['draft_id' => (string) $d->id, 'subject' => 'Plan', 'body_text' => 'Second go']), $this->user->id);
        $this->outbox()->deliverDue();
        $drafts = array_values($this->folder('INBOX.Drafts'));
        $this->assertCount(1, $drafts, 'the older copy is replaced');
        $this->assertStringContainsString('Second go', $drafts[0]['raw']);
        $this->assertSame(0, MailMessage::where('message_key', $firstKey)->count());

        $this->outbox()->queue($this->compose($a, ['draft_id' => (string) $d->id]), $this->user->id);
        $this->outbox()->deliverDue();
        $this->assertSame([], $this->folder('INBOX.Drafts'), 'a sent draft leaves Drafts');
        $this->assertCount(1, $this->sent());
    }

    public function test_attachments_programs_are_refused_and_forwarded_files_go_along(): void
    {
        $a = $this->account();
        $parent = $this->inquiry($a, ['id' => 'brief@customer.example.test', 'attach' => ['brief.pdf' => '%PDF the brief']]);
        try {
            $this->outbox()->upload($this->user->id, 'setup.pdf.exe', 'application/octet-stream', 'MZ');
            $this->fail('programs are refused');
        } catch (OutboxRefused $e) {
            $this->assertSame('blocked_file', $e->reason);
        }
        try {
            $this->outbox()->upload($this->user->id, 'big.zip', 'application/zip', str_repeat('x', Outbox::MAX_FILE + 1));
            $this->fail('a file over 15 MB is refused');
        } catch (OutboxRefused $e) {
            $this->assertSame('too_large', $e->reason);
        }
        $up = $this->outbox()->upload($this->user->id, "../../quote\r\n.pdf", 'application/pdf', '%PDF our quote');
        $this->assertSame('quote.pdf', $up->filename);

        $fwd = $parent->attachments()->firstOrFail();
        $this->outbox()->queue($this->compose($a, [
            'mode' => 'forward', 'reply_to_message_id' => (string) $parent->id, 'subject' => 'Fwd: Website quote',
            'to' => [['address' => 'partner@agency.example.test']], 'upload_ids' => [(string) $up->id], 'forward_attachment_ids' => [(string) $fwd->id],
        ]), $this->user->id);
        $this->outbox()->deliverDue();
        $raw = $this->sent()[0]['raw'];
        $this->assertStringContainsString('filename=quote.pdf', $raw);
        $this->assertStringContainsString('filename=brief.pdf', $raw);
        $this->assertStringContainsString(base64_encode('%PDF the brief'), str_replace("\r\n", '', $raw));
        $this->assertStringNotContainsString('In-Reply-To:', $raw, 'a forward is not a reply');
        $this->assertFalse($parent->refresh()->answered);

        // Someone else's upload is not theirs to send.
        $other = User::factory()->create(['is_admin' => true]);
        $this->expectException(OutboxRefused::class);
        $this->outbox()->queue($this->compose($a, ['upload_ids' => [(string) $up->id]]), $other->id);
    }

    public function test_header_injection_and_a_mailbox_without_an_outgoing_server(): void
    {
        $a = $this->account();
        $this->outbox()->queue($this->compose($a, ['subject' => "Hi\r\nBcc: victim@example.test", 'to' => [['name' => "Eve\r\nX-Evil: 1", 'address' => 'eve@customer.example.test']]]), $this->user->id);
        $this->outbox()->deliverDue();
        $head = substr($this->sent()[0]['raw'], 0, (int) strpos($this->sent()[0]['raw'], "\r\n\r\n"));
        $this->assertStringNotContainsString("\r\nBcc:", $head);
        $this->assertStringNotContainsString("\r\nX-Evil:", $head);
        $this->assertSame(['eve@customer.example.test'], $this->sent()[0]['to']);

        $readOnly = $this->account(['email_address' => 'old@pastatrade101.example.test', 'smtp_host' => null]);
        try {
            $this->outbox()->queue($this->compose($readOnly), $this->user->id);
            $this->fail('a read-only mailbox cannot send');
        } catch (OutboxRefused $e) {
            $this->assertSame('cannot_send', $e->reason);
        }
    }

    public function test_hostinger_mailboxes_get_their_outgoing_server_and_the_test_checks_sending(): void
    {
        $a = app(Accounts::class)->create([
            'display_name' => 'P', 'email_address' => 'info@pastatrade101.example.test', 'username' => 'info@pastatrade101.example.test', 'password' => 'pw',
            'imap_host' => 'imap.hostinger.com', 'imap_port' => 993, 'imap_security' => 'ssl', 'sync_days' => 90,
        ]);
        $this->assertSame(['smtp.hostinger.com', 465, 'ssl'], [$a->smtp_host, $a->smtp_port, $a->smtp_security]);

        $r = app(Accounts::class)->test(['display_name' => '', 'email_address' => '', 'username' => 'u@example.test', 'password' => 'wrong', 'imap_host' => 'imap.example.com', 'imap_port' => 993,
            'imap_security' => 'ssl', 'smtp_host' => 'smtp.example.com', 'smtp_port' => 465, 'smtp_security' => 'ssl']);
        $this->assertFalse($r['sending']['ok']);
        $this->assertStringContainsString('password', $r['sending']['message']);

        $this->actingAs($this->user)->post(route('admin.mail.accounts.store'), [
            'display_name' => 'Sales', 'email_address' => 'sales@pastatrade101.example.test', 'username' => 'sales@pastatrade101.example.test', 'password' => 'pw',
            'imap_host' => 'imap.example.com', 'imap_port' => 993, 'imap_security' => 'ssl', 'smtp_host' => 'smtp.example.com', 'smtp_port' => 587, 'smtp_security' => 'ssl',
        ])->assertSessionHasErrors('smtp_security');
    }

    public function test_the_admin_composer_endpoints(): void
    {
        $a = $this->account();
        $parent = $this->inquiry($a);
        $this->actingAs($this->user)->get(route('admin.mail.index', ['thread' => $parent->mail_thread_id]))
            ->assertInertia(fn (Assert $p) => $p->where('compose.senders.0.email_address', 'info@pastatrade101.example.test')
                ->where('compose.senders.0.signature_text', "Pastory\nPastatrade101")
                ->where('compose.undo_seconds', 10)
                ->where('thread.can_send', true)
                ->where('overview.can_send', true));

        $up = $this->postJson(route('admin.mail.uploads'), ['file' => UploadedFile::fake()->createWithContent('price list.pdf', '%PDF prices')])->assertCreated();
        $this->postJson(route('admin.mail.uploads'), ['file' => UploadedFile::fake()->createWithContent('run.bat', '@echo')])
            ->assertStatus(422)->assertJsonPath('code', 'blocked_file');

        $body = $this->compose($a, ['mode' => 'reply', 'reply_to_message_id' => (string) $parent->id, 'upload_ids' => [$up->json('id')]]);
        $first = $this->postJson(route('admin.mail.send'), $body)->assertStatus(202)->assertJsonPath('status', 'queued');
        $this->postJson(route('admin.mail.send'), $body)->assertOk()->assertJsonPath('id', $first->json('id'));
        $this->postJson(route('admin.mail.send'), [...$body, 'idempotency_key' => (string) Str::uuid(), 'to' => [['address' => 'not an address']]])
            ->assertStatus(422)->assertJsonValidationErrors('to.0.address');

        $id = $first->json('id');
        $this->postJson(route('admin.mail.outbox.undo', ['outbox' => $id]))->assertOk()->assertJsonPath('item.status', 'draft');
        $this->getJson(route('admin.mail.outbox'))->assertOk()->assertJsonPath('items.0.status', 'draft')->assertJsonPath('items.0.uploads.0.filename', 'price list.pdf');
        $this->getJson(route('admin.mail.contacts', ['q' => 'ami']))->assertOk()->assertJsonPath('contacts.0.address', 'amina@customer.example.test');

        // Another admin cannot touch this person's outbox.
        $this->actingAs(User::factory()->create(['is_admin' => true]))->postJson(route('admin.mail.outbox.cancel', ['outbox' => $id]))->assertNotFound();
    }

    public function test_the_phone_app_sends_and_follows_its_outbox(): void
    {
        $a = $this->account();
        $parent = $this->inquiry($a);
        $token = AppToken::issue($this->user, 'Phone')[1];
        $h = ['Authorization' => "Bearer {$token}", 'Accept' => 'application/json'];

        $this->getJson('/api/mail/overview', $h)->assertOk()
            ->assertJsonPath('data.can_send', true)
            ->assertJsonPath('data.accounts.0.can_send', true)
            ->assertJsonPath('data.accounts.0.signature_text', "Pastory\nPastatrade101");
        $this->getJson('/api/auth/me', $h)->assertOk()->assertJsonPath('data.permissions', ['mail.view', 'mail.send', 'checks.view']);

        $up = $this->call('POST', '/api/mail/uploads?filename='.rawurlencode('plan.pdf').'&type=application%2Fpdf', [], [], [], $this->transformHeadersToServerVars($h + ['Content-Type' => 'application/octet-stream']), '%PDF plan');
        $up->assertCreated()->assertJsonPath('data.filename', 'plan.pdf')->assertJsonPath('data.size_bytes', 9);
        $this->call('POST', '/api/mail/uploads?filename=x.js', [], [], [], $this->transformHeadersToServerVars($h), 'alert(1)')
            ->assertStatus(422)->assertJsonPath('errors.0.code', 'blocked_file');

        $body = $this->compose($a, ['mode' => 'reply', 'reply_to_message_id' => (string) $parent->id, 'subject' => 'Re: Website quote', 'upload_ids' => [$up->json('data.id')]]);
        $sent = $this->postJson('/api/mail/send', $body, $h)->assertStatus(202)->assertJsonPath('data.status', 'queued');
        $this->postJson('/api/mail/send', $body, $h)->assertOk()->assertJsonPath('data.id', $sent->json('data.id'));
        $this->getJson("/api/mail/threads/{$parent->mail_thread_id}", $h)->assertOk()
            ->assertJsonPath('data.can_send', true)
            ->assertJsonPath('data.outbox.0.status', 'queued');

        // The phone sends at once: no undo wait.
        $this->outbox()->deliverDue();
        $this->getJson('/api/mail/outbox', $h)->assertOk()
            ->assertJsonPath('data.items.0.status', 'sent')
            ->assertJsonPath('data.items.0.to_list.0.address', 'amina@customer.example.test')
            ->assertJsonPath('data.items.0.uploads.0.filename', 'plan.pdf')
            ->assertJsonPath('data.items.0.thread_id', (string) $parent->mail_thread_id);

        $this->postJson('/api/mail/send', $this->compose($a, ['to' => []]), $h)->assertStatus(422)->assertJsonPath('errors.0.code', 'no_recipients');

        $cut = $this->postJson('/api/mail/send', $this->compose($a, ['to' => [['address' => 'x@cut.example.test']]]), $h)->json('data.id');
        $this->outbox()->deliverDue();
        $this->postJson("/api/mail/outbox/{$cut}/retry", ['confirm_maybe_sent' => false], $h)->assertStatus(409)->assertJsonPath('errors.0.code', 'maybe_sent');
        $this->postJson("/api/mail/outbox/{$cut}/retry", ['confirm_maybe_sent' => true], $h)->assertOk();
        $this->postJson("/api/mail/outbox/{$cut}/cancel", [], $h)->assertOk()->assertJsonPath('data.status', 'cancelled');

        $draft = $this->postJson('/api/mail/drafts', $this->compose($a, ['subject' => 'Later']), $h)->assertOk()->json('data.id');
        $this->deleteJson("/api/mail/drafts/{$draft}", [], $h)->assertOk();
        $this->deleteJson("/api/mail/drafts/{$draft}", [], $h)->assertStatus(409);
    }
}
