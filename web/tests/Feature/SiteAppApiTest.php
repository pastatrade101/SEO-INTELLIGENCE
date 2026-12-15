<?php

namespace Tests\Feature;

use App\Mailbox\Accounts;
use App\Mailbox\Provider\DevMailbox;
use App\Mailbox\Provider\FakeProvider;
use App\Mailbox\Provider\MailProvider;
use App\Mailbox\Syncer;
use App\Models\AppToken;
use App\Models\MailAttachment;
use App\Models\MailThread;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Tests\TestCase;

/**
 * The Makutano Sites phone app's view of the portal: sign-in with an admin's
 * Supabase account, mail only, every answer in the app's envelope.
 */
class SiteAppApiTest extends TestCase
{
    use RefreshDatabase;

    private const UID = '3c1d2e4f-5a6b-4c7d-8e9f-0a1b2c3d4e5f';

    private array $server = ['host' => 'imap.example.com', 'port' => 993, 'security' => 'ssl', 'username' => 'info@pastatrade101.example.test'];

    protected function setUp(): void
    {
        parent::setUp();
        FakeProvider::reset();
        $this->app->instance(MailProvider::class, new FakeProvider);
        config([
            'services.supabase' => ['url' => 'https://supabase.test', 'key' => 'sb_publishable_test'],
            'mailbox.secret_key' => base64_encode(random_bytes(32)),
            'mailbox.sync' => 'on',
            'mailbox.connect' => ['url' => 'https://connect.test', 'key' => null],
        ]);
        Http::preventStrayRequests();
        Http::fake([
            'supabase.test/auth/v1/token?grant_type=password' => fn (Request $r) => $r['password'] === 'right'
                ? Http::response(['access_token' => 'at', 'user' => ['id' => self::UID, 'email' => 'owner@example.test', 'user_metadata' => ['full_name' => 'Owner']]])
                : Http::response(['error_code' => 'invalid_credentials'], 400),
            'supabase.test/auth/v1/logout?scope=local' => Http::response(null, 204),
        ]);
    }

    private function token(): string
    {
        $user = User::factory()->create(['supabase_id' => self::UID, 'is_admin' => true]);

        return AppToken::issue($user, 'Phone')[1];
    }

    private function mailbox(): void
    {
        $fake = new FakeProvider;
        $fake->deliver($this->server, DevMailbox::message(['id' => 'q@example.test', 'from' => 'Amina <amina@example.test>', 'subject' => 'Website quote',
            'text' => 'Hello', 'html' => '<p>Hello <img src="https://t.example/p.gif"></p>', 'attach' => ['brief.pdf' => '%PDF brief'], 'date' => time() - 60]));
        $a = app(Accounts::class)->create(['display_name' => 'Pastatrade101', 'email_address' => 'info@pastatrade101.example.test', 'username' => $this->server['username'],
            'password' => 'pw', 'imap_host' => 'imap.example.com', 'imap_port' => 993, 'imap_security' => 'ssl', 'sync_days' => 90]);
        app(Syncer::class)->sync($a);
    }

    public function test_the_app_finds_the_site_and_its_name(): void
    {
        $this->getJson('/api/health')->assertOk()->assertExactJson([
            'success' => true, 'message' => 'OK', 'data' => ['service' => 'seo-check', 'name' => config('mailbox.site_name'), 'mail' => true],
        ]);
        $this->getJson('/api/branding')->assertOk()->assertJsonPath('success', true)->assertJsonPath('data.logo_url', url('/brand/email-logo.png'));
        $this->getJson('/api/nowhere')->assertNotFound()->assertJson(['success' => false, 'errors' => [['code' => 'not_found']]]);
    }

    public function test_only_a_portal_admin_signs_in_and_sees_mail_only(): void
    {
        User::factory()->create(['supabase_id' => self::UID, 'is_admin' => true]);

        $this->postJson('/api/auth/login', ['email' => 'owner@example.test', 'password' => 'wrong'])
            ->assertStatus(401)->assertJson(['success' => false, 'errors' => [['code' => 'invalid_credentials']]]);
        $this->postJson('/api/auth/login', ['email' => 'not-an-email'])
            ->assertStatus(422)->assertJson(['success' => false, 'errors' => [['code' => 'invalid']]]);

        $res = $this->postJson('/api/auth/login', ['email' => 'owner@example.test', 'password' => 'right', 'device_name' => 'Pixel'])->assertOk();
        $token = $res->json('data.token');
        $this->assertStringStartsWith('pt_', $token);
        $this->assertSame('owner', $res->json('data.user.role'));
        $this->assertSame(['mail.view', 'mail.send', 'checks.view'], $res->json('data.user.permissions'));
        $this->assertSame(hash('sha256', $token), AppToken::sole()->token_hash, 'only a hash is stored');

        $this->withToken($token)->getJson('/api/auth/me')->assertOk()->assertJsonPath('data.email', 'owner@example.test')->assertJsonPath('data.permissions', ['mail.view', 'mail.send', 'checks.view']);
        $this->withToken($token)->postJson('/api/auth/logout')->assertOk();
        $this->withToken($token)->getJson('/api/auth/me')->assertStatus(401)->assertJsonPath('errors.0.code', 'unauthenticated');
    }

    public function test_a_supabase_account_that_is_not_a_portal_admin_is_refused(): void
    {
        User::factory()->create(['supabase_id' => self::UID, 'is_admin' => false]);
        $this->postJson('/api/auth/login', ['email' => 'owner@example.test', 'password' => 'right'])->assertStatus(401);
        $this->assertSame(0, AppToken::count());
    }

    public function test_mail_needs_a_token_and_a_cookie_does_not_count(): void
    {
        $admin = User::factory()->admin()->create();
        $this->getJson('/api/mail/overview')->assertStatus(401);
        $this->actingAs($admin)->getJson('/api/mail/overview')->assertStatus(401);
        $this->withToken('pt_'.str_repeat('x', 48))->getJson('/api/mail/threads')->assertStatus(401);

        $token = $this->token();
        User::where('supabase_id', self::UID)->update(['is_admin' => false]);
        $this->withToken($token)->getJson('/api/mail/overview')->assertStatus(401);
    }

    public function test_the_app_reads_mail_in_the_shape_it_expects_and_never_sees_secrets(): void
    {
        $this->mailbox();
        $token = $this->token();

        $overview = $this->withToken($token)->getJson('/api/mail/overview')->assertOk()->assertHeader('Cache-Control', 'no-store, private');
        $overview->assertJsonPath('data.can_send', false)->assertJsonPath('data.outbox', ['draft' => 0, 'queued' => 0, 'sending' => 0, 'failed' => 0]);
        $account = $overview->json('data.accounts.0');
        $this->assertIsString($account['id']);
        $this->assertSame(1, $account['unread']);
        $this->assertFalse($account['can_send']);
        $body = $overview->getContent();
        foreach (['secret', 'imap_host', 'username', 'password', '"pw"'] as $hidden) {
            $this->assertStringNotContainsString($hidden, $body);
        }

        $list = $this->withToken($token)->getJson('/api/mail/threads?box=inbox&limit=20')->assertOk();
        $row = $list->json('data.threads.0');
        $this->assertSame('Website quote', $row['subject']);
        $this->assertIsBool($row['has_attachments']);
        $this->assertIsBool($row['flagged']);
        $this->assertNull($list->json('data.next_cursor'));
        $this->withToken($token)->getJson('/api/mail/threads?box=nonsense')->assertStatus(422);

        $thread = $this->withToken($token)->getJson('/api/mail/threads/'.$row['id'])->assertOk();
        $m = $thread->json('data.thread.messages.0');
        $this->assertSame('Hello', $m['body_text']);
        $this->assertSame(1, $m['remote_images']);
        $this->assertStringNotContainsString(' src="https://t.example', $m['html']);
        $this->assertSame('brief.pdf', $m['attachments'][0]['filename']);
        $this->assertFalse($thread->json('data.can_send'));
        $this->assertSame([], $thread->json('data.links'));
        $shown = $this->withToken($token)->getJson('/api/mail/threads/'.$row['id'].'?images='.$m['id'])->json('data.thread.messages.0.html');
        $this->assertStringContainsString(' src="https://t.example/p.gif"', $shown);

        $file = $this->withToken($token)->get('/api/mail/attachments/'.MailAttachment::sole()->id)->assertOk();
        $this->assertSame('%PDF brief', $file->getContent());
        $this->assertSame('application/pdf', $file->headers->get('X-Content-Type'));

        $this->withToken($token)->postJson('/api/mail/actions', ['action' => 'flag', 'thread_ids' => [$row['id']]])->assertOk()->assertJsonPath('data.changed', 1);
        $this->assertTrue(MailThread::sole()->flagged);
        $this->withToken($token)->postJson('/api/mail/actions', ['action' => 'delete', 'thread_ids' => [$row['id']]])
            ->assertStatus(422)->assertJsonPath('errors.0.code', 'not_in_trash');
        $this->withToken($token)->patchJson('/api/mail/threads/'.$row['id'], ['status' => 'closed'])->assertOk()->assertJsonPath('data.status', 'closed');

        $this->withToken($token)->getJson('/api/mail/contacts?q=ami')->assertOk()->assertJsonPath('data.contacts.0.address', 'amina@example.test');
        $this->withToken($token)->getJson('/api/mail/outbox')->assertOk()->assertJsonPath('data.items', []);
        $this->withToken($token)->getJson('/api/mail/templates')->assertOk()->assertJsonPath('data.templates', []);
        $this->withToken($token)->getJson('/api/mail/assignees')->assertOk()->assertJsonStructure(['data' => ['people']]);
        $this->withToken($token)->getJson('/api/mail/threads/999999')->assertNotFound()->assertJsonPath('errors.0.code', 'not_found');
        $this->withToken($token)->postJson('/api/mail/accounts/'.$account['id'].'/sync')->assertOk()->assertJsonPath('success', true);
    }

    public function test_phone_alerts_need_the_connect_key_and_then_register_the_phone(): void
    {
        $token = $this->token();
        $this->withToken($token)->postJson('/api/devices', ['token' => 'fcm-token', 'platform' => 'android'])
            ->assertStatus(409)->assertJsonPath('errors.0.code', 'not_linked');

        config(['mailbox.connect.key' => 'connect-key']);
        Http::fake(['connect.test/api/v1/site-app/devices' => Http::response(['success' => true, 'data' => ['id' => 'd1']])]);
        $this->withToken($token)->postJson('/api/devices', ['token' => 'fcm-token', 'platform' => 'android', 'device_name' => 'Pixel'])
            ->assertOk()->assertJsonPath('data.topics', ['mail', 'enquiries']);
        $sent = collect(Http::recorded())->map(fn ($r) => $r[0])->first(fn (Request $r) => str_contains($r->url(), '/site-app/devices'));
        $this->assertSame(['mail', 'enquiries'], $sent['topics'], 'mail, and the topic new checks go out on');
        $this->assertSame('Bearer connect-key', $sent->header('Authorization')[0]);
        $this->deleteJson('/api/devices', ['token' => 'fcm-token'])->assertOk();
    }
}
