<?php

namespace Tests\Feature;

use App\Mailbox\Accounts;
use App\Mailbox\Idler;
use App\Mailbox\Provider\DevMailbox;
use App\Mailbox\Provider\FakeProvider;
use App\Mailbox\Provider\MailProvider;
use App\Mailbox\Provider\MailSession;
use App\Mailbox\Provider\MailWatch;
use App\Mailbox\Sealer;
use App\Mailbox\Syncer;
use App\Models\MailAccount;
use App\Models\MailMessage;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/** Instant mail: the IDLE watcher reads new mail and pushes it the moment the inbox changes. */
class MailIdleTest extends TestCase
{
    use RefreshDatabase;

    private FakeProvider $fake;

    private array $server = ['host' => 'imap.example.com', 'port' => 993, 'security' => 'ssl', 'username' => 'info@pastatrade101.example.test'];

    protected function setUp(): void
    {
        parent::setUp();
        FakeProvider::reset();
        $this->fake = new FakeProvider;
        $this->app->instance(MailProvider::class, $this->fake);
        config([
            'mailbox.secret_key' => base64_encode(random_bytes(32)),
            'mailbox.sync' => 'on',
            'mailbox.idle' => true,
            'mailbox.connect' => ['url' => 'https://connect.test', 'key' => 'connect-key'],
        ]);
        Http::preventStrayRequests();
        Http::fake(['connect.test/*' => Http::response(['success' => true, 'data' => ['devices' => 1, 'sent' => 1, 'pruned' => 0]])]);
    }

    private function account(array $over = []): MailAccount
    {
        $this->fake->deliver([...$this->server, ...array_intersect_key($over, ['host' => 1])], DevMailbox::message(['id' => 'old@example.test', 'from' => 'Old <old@example.test>', 'subject' => 'Old', 'text' => 'x', 'date' => time() - 3600]));
        $a = app(Accounts::class)->create([
            'display_name' => 'Pastatrade101', 'email_address' => $over['email'] ?? 'info@pastatrade101.example.test', 'username' => $this->server['username'],
            'password' => 'right', 'imap_host' => $over['host'] ?? 'imap.example.com', 'imap_port' => 993, 'imap_security' => 'ssl', 'sync_days' => 90,
        ]);
        app(Syncer::class)->sync($a);
        User::factory()->admin()->create();

        return $a->refresh();
    }

    private function idler(?MailProvider $provider = null): Idler
    {
        return new Idler($provider ?? $this->fake, app(Sealer::class), app(Syncer::class), settle: 0.0, gap: 0.0);
    }

    private function pushes(): array
    {
        return collect(Http::recorded())->map(fn ($r) => $r[0])->filter(fn (Request $r) => str_contains($r->url(), '/site-app/push'))->values()->all();
    }

    public function test_new_mail_is_read_and_pushed_as_soon_as_the_inbox_says_so(): void
    {
        $a = $this->account();
        $idler = $this->idler();
        $idler->reload();
        $idler->tick(0);

        $this->assertSame('watching', $idler->states()[$a->id]['state']);
        $this->assertSame('watching', Idler::status()[$a->id]['state']);
        $this->assertSame([], $this->pushes(), 'opening the line reads once and finds nothing new');

        $this->fake->deliver($this->server, DevMailbox::message(['id' => 'now@example.test', 'from' => 'Neema <neema@example.test>', 'subject' => 'Quote for a new site', 'text' => 'Hello', 'date' => time()]));
        $idler->tick(0);

        $this->assertTrue(MailMessage::where('message_key', 'now@example.test')->exists());
        $this->assertCount(1, $this->pushes());
        $this->assertSame('Neema', $this->pushes()[0]->data()['title']);

        $idler->tick(0);
        $this->assertCount(1, $this->pushes(), 'nothing new, nothing read or pushed again');
    }

    public function test_changes_made_in_webmail_come_through_at_once(): void
    {
        $a = $this->account();
        $idler = $this->idler();
        $idler->reload();
        $idler->tick(0);
        $uid = array_key_first($this->fake->messages($this->server, 'INBOX'));
        $this->assertFalse(MailMessage::sole()->seen);

        $session = $this->fake->connect($this->server, 'right');
        $session->open('INBOX', true);
        $session->store([$uid], ['\\Seen'], true);
        $idler->tick(0);

        $this->assertTrue(MailMessage::sole()->seen);
        $this->assertSame([], $this->pushes());
    }

    public function test_new_settings_close_the_line_until_they_work_and_a_refused_password_waits_quietly(): void
    {
        $a = $this->account();
        $idler = $this->idler();
        $idler->reload();
        $idler->tick(0);

        // New settings in the portal: not watched until the next scheduled read proves them.
        app(Accounts::class)->update($a, [...$a->only(['display_name', 'email_address', 'username', 'imap_host', 'imap_port', 'imap_security', 'sync_days']), 'password' => 'new-right']);
        $idler->reload();
        $this->assertSame([], $idler->states());
        app(Syncer::class)->sync($a->refresh());
        $idler->reload();
        $idler->tick(0);
        $this->assertSame('watching', $idler->states()[$a->id]['state']);

        // The password changed on the mail server itself: the line waits instead of hammering it.
        $a->refresh()->forceFill(['secret' => app(Sealer::class)->seal('wrong', $a->id)])->save();
        $idler->reload();
        $idler->tick(0);
        $this->assertSame('waiting', $idler->states()[$a->id]['state']);
        $this->assertSame('The server refused the username or password.', $idler->states()[$a->id]['note']);
    }

    public function test_paused_mailboxes_are_not_watched_and_servers_without_idle_fall_back(): void
    {
        $a = $this->account();
        $idler = $this->idler();
        app(Accounts::class)->pause($a, true);
        $idler->reload();
        $this->assertSame([], $idler->states());

        $b = $this->account(['host' => 'noidle.example.com', 'email' => 'sales@pastatrade101.example.test']);
        $idler->reload();
        $idler->tick(0);
        $this->assertSame('unsupported', $idler->states()[$b->id]['state']);
        $this->assertStringContainsString('no IMAP IDLE', $idler->states()[$b->id]['note']);
    }

    public function test_a_dropped_line_is_read_once_and_opened_again_later(): void
    {
        $a = $this->account();
        $drops = new class($this->fake) implements MailProvider
        {
            public int $watches = 0;

            public function __construct(private readonly FakeProvider $fake) {}

            public function connect(array $server, string $password): MailSession
            {
                return $this->fake->connect($server, $password);
            }

            public function send(array $server, string $password, string $from, array $recipients, string $raw): string
            {
                return $this->fake->send($server, $password, $from, $recipients, $raw);
            }

            public function checkSending(array $server, string $password): void
            {
                $this->fake->checkSending($server, $password);
            }

            public function watch(array $server, string $password, string $folder): MailWatch
            {
                $this->watches++;

                return new class implements MailWatch
                {
                    public function stream()
                    {
                        return null;
                    }

                    public function changes(): array
                    {
                        return ['closed'];
                    }

                    public function renew(): array
                    {
                        return ['closed'];
                    }

                    public function close(): void {}
                };
            }
        };
        $before = MailAccount::find($a->id)->last_synced_at;
        $this->travel(1)->seconds();

        $idler = $this->idler($drops);
        $idler->reload();
        $idler->tick(0);
        $idler->tick(0);

        $this->assertSame('reconnecting', $idler->states()[$a->id]['state']);
        $this->assertSame(1, $drops->watches, 'waits before opening again');
        $this->assertTrue(MailAccount::find($a->id)->last_synced_at->gt($before), 'read once in case mail came while the line was down');
    }

    public function test_the_mailboxes_page_says_which_inbox_is_instant(): void
    {
        $a = $this->account();
        $idler = $this->idler();
        $idler->reload();
        $idler->tick(0);

        $this->actingAs(User::factory()->admin()->create())->get('/admin/mail/accounts')->assertOk()
            ->assertInertia(fn (Assert $p) => $p->where('accounts.0.instant', 'watching')->where('setup.idle_on', true));
    }

    public function test_the_command_says_when_it_is_off_and_watches_when_on(): void
    {
        config(['mailbox.idle' => false, 'mailbox.send' => false]);
        $this->artisan('mail:idle', ['--off-wait' => 0])->expectsOutputToContain('off')->assertSuccessful();

        config(['mailbox.send' => true]);
        $this->artisan('mail:idle', ['--seconds' => 1])->expectsOutputToContain('sending only')->assertSuccessful();

        config(['mailbox.idle' => true]);
        $this->artisan('mail:idle', ['--seconds' => 1])->expectsOutputToContain('watching and sending')->assertSuccessful();
        $this->assertSame([], Idler::status(), 'the status clears when the watcher stops');
    }
}
