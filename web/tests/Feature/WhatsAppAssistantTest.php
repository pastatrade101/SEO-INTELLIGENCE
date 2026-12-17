<?php

namespace Tests\Feature;

use App\Assistant\Conversation;
use App\Assistant\Processor;
use App\Assistant\Script;
use App\Assistant\SiteChecks;
use App\Assistant\WebhookSecret;
use App\Jobs\ProcessWhatsAppChat;
use App\Jobs\SendWhatsAppAlert;
use App\Models\ConnectWebhook;
use App\Models\QuoteRequest;
use App\Models\Scan;
use App\Models\User;
use App\Models\WhatsAppBotEvent;
use App\Models\WhatsAppBotMessage;
use App\Models\WhatsAppBotSession;
use App\Models\WorkSample;
use App\Support\SiteAddress;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Queue;
use Illuminate\Support\Sleep;
use Illuminate\Support\Str;
use Illuminate\Testing\TestResponse;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/**
 * The WhatsApp assistant (docs/whatsapp-assistant.md): Connect's signed
 * webhook in, one question at a time, the request into /admin/quotes and the
 * owner's alert out, a person taking over, reminders and unfinished chats.
 * Each customer message goes through the real webhook and processor; only
 * Connect (HTTP), DNS and the SEO engine are faked.
 */
class WhatsAppAssistantTest extends TestCase
{
    use RefreshDatabase;

    private const SECRET = 'whsec_test_assistant';

    private const CHAT = '7c1e2d3f-4a5b-4c6d-8e7f-9a0b1c2d3e4f';

    /** Test numbers only. */
    private const CUSTOMER = '255700000002';

    private const OWNER = '255700000001';

    /** @var list<array<string, mixed>> what the portal sent through Connect */
    private array $sent = [];

    /** @var list<array{0: int, 1: array<string, mixed>}> queued Connect answers for sends (status, body) */
    private array $sendAnswers = [];

    /** @var list<array<string, mixed>> the chat history Connect returns */
    private array $history = [];

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'mailbox.connect' => ['url' => 'https://connect.test', 'key' => 'mk_test_portal', 'whatsapp' => true],
            'mailbox.whatsapp_alerts' => ['to' => '0700000001', 'template' => 'portal_alert', 'language' => 'en', 'events' => 'check,mail,quote,review', 'max_per_hour' => 50],
            'whatsapp_assistant.on' => true,
            'whatsapp_assistant.webhook_secret' => self::SECRET,
            'whatsapp_assistant.ignore' => '',
        ]);
        Queue::fake([ProcessWhatsAppChat::class, SendWhatsAppAlert::class]);
        $this->app->instance(SiteAddress::class, new class extends SiteAddress
        {
            protected function lookup(string $host): string
            {
                return $host === 'nowhere.co.tz' ? $host : '93.184.216.34';
            }
        });
        Http::preventStrayRequests();
        Http::fake(function (Request $request) {
            $url = $request->url();
            if ($request->method() === 'POST' && str_ends_with($url, '/api/v1/whatsapp/messages')) {
                [$status, $body] = array_shift($this->sendAnswers) ?? [201, null];
                if ($status >= 300) {
                    return Http::response($body, $status);
                }
                $this->sent[] = ['content' => $request->data()['content'], 'key' => $request->header('Idempotency-Key')[0] ?? null, 'conversationId' => $request->data()['conversationId'] ?? null];

                return Http::response(['success' => true, 'data' => ['id' => (string) Str::uuid(), 'waMessageId' => 'wamid.bot.'.count($this->sent)]], 201);
            }
            if ($request->method() === 'GET' && str_contains($url, '/api/v1/conversations/'.self::CHAT.'/messages')) {
                return Http::response(['success' => true, 'data' => $this->history]);
            }
            if (str_ends_with($url, '/api/v1/site-app/push')) {
                return Http::response(['success' => true, 'data' => ['sent' => 1]]);
            }

            return Http::response(['success' => false, 'error' => ['code' => 'NOT_FOUND', 'message' => 'not faked: '.$url]], 404);
        });
    }

    // Helpers ------------------------------------------------------------------

    private function deliver(string $event, array $data, ?string $id = null, ?int $timestamp = null, ?string $occurredAt = null): TestResponse
    {
        $body = json_encode(['id' => $id ?? 'evt_'.Str::uuid(), 'event' => $event, 'tenantId' => 'tenant', 'occurredAt' => $occurredAt ?? now()->toIso8601String(), 'data' => $data]);
        $timestamp ??= time();

        return $this->call('POST', '/api/connect/events', [], [], [], [
            'CONTENT_TYPE' => 'application/json',
            'HTTP_X_CONNECT_TIMESTAMP' => (string) $timestamp,
            'HTTP_X_CONNECT_SIGNATURE' => 'sha256='.WebhookSecret::sign(self::SECRET, $body, $timestamp),
        ], $body);
    }

    /** The customer writes (or taps a button or list row), and the chat runs. */
    private function customer(string $text, ?string $tap = null, string $type = 'text', string $from = self::CUSTOMER, ?string $id = null): void
    {
        $this->deliver('message.received', [
            'conversationId' => self::CHAT, 'from' => $from, 'type' => $tap !== null ? 'interactive' : $type, 'text' => $text,
            'contactName' => 'Asha Mushi 🌸', 'waMessageId' => 'wamid.in.'.Str::random(8), 'buttonPayload' => $tap,
        ], $id)->assertOk();
        app(Processor::class)->run(self::CHAT);
    }

    private function last(): array
    {
        $this->assertNotEmpty($this->sent, 'The assistant sent nothing.');

        return end($this->sent)['content'];
    }

    private static function body(array $content): string
    {
        return $content['type'] === 'text' ? $content['text'] : $content['interactive']['body']['text'];
    }

    /** @return list<string> the ids of the buttons or list rows in a message */
    private static function choices(array $content): array
    {
        if ($content['type'] !== 'interactive') {
            return [];
        }
        $i = $content['interactive'];
        if ($i['type'] === 'button') {
            return array_map(fn ($b) => $b['reply']['id'], $i['action']['buttons']);
        }

        return collect($i['action']['sections'])->flatMap(fn ($s) => array_column($s['rows'], 'id'))->all();
    }

    private function chat(): WhatsAppBotSession
    {
        return WhatsAppBotSession::query()->where('conversation_id', self::CHAT)->latest('id')->firstOrFail();
    }

    // The webhook ----------------------------------------------------------------

    public function test_the_webhook_takes_only_signed_fresh_deliveries_and_keeps_each_event_once(): void
    {
        $data = ['conversationId' => self::CHAT, 'from' => self::CUSTOMER, 'type' => 'text', 'text' => 'Hi', 'buttonPayload' => null];

        $this->deliver('message.received', $data, 'evt_1')->assertOk();
        $this->deliver('message.received', $data, 'evt_1')->assertOk();
        $this->assertSame(1, WhatsAppBotEvent::count());
        Queue::assertPushed(ProcessWhatsAppChat::class, 1);

        // A wrong signature, and a captured delivery replayed ten minutes later.
        $body = json_encode(['id' => 'evt_2', 'event' => 'message.received', 'data' => $data]);
        $this->call('POST', '/api/connect/events', [], [], [], ['CONTENT_TYPE' => 'application/json', 'HTTP_X_CONNECT_TIMESTAMP' => (string) time(),
            'HTTP_X_CONNECT_SIGNATURE' => 'sha256='.str_repeat('a', 64)], $body)->assertStatus(401);
        $this->deliver('message.received', $data, 'evt_3', time() - 600)->assertStatus(401);

        // The Stripe-style header Connect also sends.
        $t = time();
        $body = json_encode(['id' => 'evt_4', 'event' => 'message.received', 'data' => $data]);
        $this->call('POST', '/api/connect/events', [], [], [], ['CONTENT_TYPE' => 'application/json',
            'HTTP_X_MAKUTANO_SIGNATURE' => 't='.$t.',v1='.WebhookSecret::sign(self::SECRET, $body, $t)], $body)->assertOk();

        // Events the assistant does not use are acknowledged, not kept.
        $this->deliver('customer.created', ['id' => 'x'])->assertOk();
        $this->assertSame(2, WhatsAppBotEvent::count());
    }

    public function test_the_webhook_refuses_everything_until_a_secret_is_set_and_prefers_the_stored_one(): void
    {
        config(['whatsapp_assistant.webhook_secret' => '']);
        $this->deliver('message.received', ['conversationId' => self::CHAT])->assertStatus(503);

        ConnectWebhook::create(['endpoint_id' => 'ep_1', 'url' => 'https://seo.test/api/connect/events', 'secret' => self::SECRET]);
        $this->deliver('message.received', ['conversationId' => self::CHAT, 'from' => self::CUSTOMER, 'type' => 'text', 'text' => 'Hi'])->assertOk();
        // Encrypted at rest.
        $this->assertStringNotContainsString(self::SECRET, (string) \DB::table('connect_webhooks')->value('secret'));
    }

    public function test_while_off_events_are_kept_as_done_and_nobody_is_answered(): void
    {
        config(['whatsapp_assistant.on' => false]);
        $this->customer('Hi');

        $this->assertNotNull(WhatsAppBotEvent::first()->processed_at);
        $this->assertSame([], $this->sent);
        Queue::assertNothingPushed();
    }

    // A whole chat -------------------------------------------------------------

    public function test_a_customer_is_guided_from_hello_to_a_request_in_the_portal(): void
    {
        $this->customer('Hi there');
        $menu = $this->last();
        $this->assertSame('list', $menu['interactive']['type']);
        $this->assertStringContainsString('Hi Asha 👋 Welcome to *Pastatrade101*', self::body($menu));
        $this->assertSame(['svc:website', 'svc:seo', 'svc:app', 'svc:branding', 'svc:other', 'human', 'lang:sw'], self::choices($menu));
        $this->assertSame(self::CHAT, end($this->sent)['conversationId']);

        $this->customer('New website', 'svc:website');
        $this->assertStringContainsString('mobile-first websites', self::body($this->last()));
        $this->assertContains('opt:website_kind:shop', self::choices($this->last()));

        $this->customer('Online shop', 'opt:website_kind:shop');
        $this->assertSame(['opt:timeline:month', 'opt:timeline:quarter', 'opt:timeline:exploring'], self::choices($this->last()));

        $this->customer('This month', 'opt:timeline:month');
        $name = $this->last();
        $this->assertSame(['name:profile'], self::choices($name));
        $this->assertSame('Asha Mushi', $name['interactive']['action']['buttons'][0]['reply']['title']);

        $this->customer('Asha Mushi', 'name:profile');
        $confirm = self::body($this->last());
        foreach (['*Service:* New website', '*Type:* Online shop', '*Start:* This month', '*Name:* Asha Mushi'] as $line) {
            $this->assertStringContainsString($line, $confirm);
        }

        $this->customer('Send request', 'confirm:send');
        $thanks = $this->last();
        $this->assertSame('text', $thanks['type']);
        $this->assertTrue($thanks['previewUrl']);
        $this->assertStringContainsString('Thank you Asha 🙏', $thanks['text']);
        $this->assertStringContainsString('https://pastatrade101.com/#work', $thanks['text']);
        // pastatrade101.com has no /work/ page: the link goes to the home page's work section.
        $this->assertStringNotContainsString('/work/', $thanks['text'].json_encode(config('whatsapp_assistant.faq.work')));

        $quote = QuoteRequest::sole();
        $this->assertSame('whatsapp', $quote->source);
        $this->assertSame('Asha Mushi', $quote->name);
        $this->assertSame('+'.self::CUSTOMER, $quote->phone);
        $this->assertNull($quote->email);
        $this->assertStringContainsString("Service: New website\nType: Online shop\nStart: This month", $quote->message);

        $s = $this->chat();
        $this->assertSame(['submitted', 'done', 'hot', 'request_sent', $quote->id], [$s->status, $s->step, $s->score, $s->ended_reason, $s->quote_request_id]);
        $this->assertSame(6, $s->bot_messages);
        $this->assertSame(6, WhatsAppBotMessage::where('status', 'sent')->count());

        Queue::assertPushed(SendWhatsAppAlert::class, fn (SendWhatsAppAlert $job) => $job->to === self::OWNER
            && $job->fields[0] === 'New WhatsApp request from Asha Mushi 🔥'
            && str_contains($job->fields[1], 'New website · Online shop · This month · 🔥 Hot · +'.self::CUSTOMER)
            && str_ends_with($job->fields[2], '/admin/whatsapp?lead='.$s->id));

        // Every reply had its own key, and a key never changes on a retry.
        $this->assertCount(6, array_unique(array_column($this->sent, 'key')));
    }

    public function test_a_first_message_in_kiswahili_naming_a_service_goes_straight_to_it(): void
    {
        $this->customer('Habari, nahitaji tovuti ya biashara yangu');

        $first = $this->last();
        $this->assertSame('sw', $this->chat()->language);
        $this->assertStringStartsWith('Habari Asha 👋 Karibu *Pastatrade101*', self::body($first));
        $this->assertStringContainsString('Unahitaji tovuti ya aina gani?', self::body($first));
        $this->assertContains('opt:website_kind:business', self::choices($first));
        $this->assertSame('Chagua', $first['interactive']['action']['button']);
    }

    public function test_typed_answers_are_understood_in_either_language(): void
    {
        $this->customer('Hello');
        $this->customer('2 '); // the second service in the menu
        $this->assertSame('seo', $this->chat()->answer('service'));

        $this->customer('menu');
        $this->customer('website please');
        $this->customer('duka la mtandaoni');
        $this->assertSame('shop', $this->chat()->answer('kind'));
        $this->customer('just exploring');
        $this->assertSame('cold', $this->chat()->score);
        $this->customer('Juma Traders Ltd');
        $this->assertSame('Juma Traders Ltd', $this->chat()->answer('name'));
        $this->customer('yes');
        $this->assertSame('submitted', $this->chat()->status);
    }

    public function test_the_seo_path_runs_a_free_check_from_the_chat(): void
    {
        $scan = Scan::create(['crawl_id' => (string) Str::uuid(), 'url' => 'https://mysite.co.tz', 'host' => 'mysite.co.tz', 'max_pages' => 50,
            'website_id' => (string) Str::uuid(), 'status' => 'running', 'intent' => 'own_site']);
        $this->mock(SiteChecks::class, fn ($m) => $m->shouldReceive('start')->once()->with('https://www.mysite.co.tz', 'www.mysite.co.tz', self::CUSTOMER)->andReturn($scan));

        $this->customer('Hi');
        $this->customer('Improve my website', 'svc:seo');
        $this->assertSame(['skip:site'], self::choices($this->last()));

        $this->customer('hello there');
        $this->assertStringContainsString("doesn't look like a website address", self::body($this->last()));
        $this->customer('nowhere.co.tz');
        $this->assertStringContainsString("doesn't look like a website address", self::body($this->last()));

        $this->customer('It is https://www.MySite.co.tz/about, thanks');
        $this->assertSame('www.mysite.co.tz', $this->chat()->answer('site'));
    }

    public function test_the_seo_check_link_is_in_the_next_question(): void
    {
        $scan = Scan::create(['crawl_id' => (string) Str::uuid(), 'url' => 'https://mysite.co.tz', 'host' => 'mysite.co.tz', 'max_pages' => 50,
            'website_id' => (string) Str::uuid(), 'status' => 'running', 'intent' => 'own_site']);
        $this->mock(SiteChecks::class, fn ($m) => $m->shouldReceive('start')->andReturn($scan));

        $this->customer('my website is not on google');
        $this->assertSame('seo', $this->chat()->answer('service'));
        $this->customer('mysite.co.tz');
        $this->assertStringContainsString(route('scans.show', $scan), self::body($this->last()));
        $this->assertSame($scan->id, $this->chat()->scan_id);
        $this->assertSame(['opt:seo_goal:traffic', 'opt:seo_goal:speed', 'opt:seo_goal:errors'], self::choices($this->last()));
    }

    public function test_no_website_yet_skips_the_check(): void
    {
        $this->mock(SiteChecks::class, fn ($m) => $m->shouldNotReceive('start'));
        $this->customer('Hi');
        $this->customer('Improve my website', 'svc:seo');
        $this->customer('No website yet', 'skip:site');

        $this->assertStringStartsWith('No problem. What matters most to you?', self::body($this->last()));
        $this->assertSame('', $this->chat()->answer('site'));
    }

    // Changing an answer, questions on the way ---------------------------------

    public function test_an_answer_can_be_changed_before_sending(): void
    {
        $this->customer('I need a logo');
        $this->customer('Logo', 'opt:brand_need:logo');
        $this->customer('In 1–3 months', 'opt:timeline:quarter');
        $this->customer('Asha', 'name:profile');
        $this->customer('Change something', 'confirm:change');
        $this->assertSame(['change:service', 'change:brand_need', 'change:timeline', 'change:name'], self::choices($this->last()));

        $this->customer('Start', 'change:timeline');
        $this->customer('This month', 'opt:timeline:month');
        // Straight back to the summary, not through the name again.
        $this->assertStringContainsString('*Start:* This month', self::body($this->last()));
        $this->assertSame('confirm', $this->chat()->step);
        $this->assertSame('hot', $this->chat()->score);
    }

    public function test_a_price_question_gets_its_prepared_answer_and_the_same_question_again(): void
    {
        $this->customer('Hi');
        $this->customer('Mobile app', 'svc:app');
        $this->customer('How much does an app cost?');

        $body = self::body($this->last());
        $this->assertStringStartsWith('Prices depend on what you need.', $body);
        $this->assertStringContainsString('Which phones should the app work on?', $body);
        $this->assertSame(0, $this->chat()->retries);
    }

    // When a person should answer ---------------------------------------------

    public function test_three_wrong_answers_in_a_row_hand_the_chat_to_a_person(): void
    {
        $this->customer('Hi');
        $this->customer('blah');
        $this->customer('blah blah');
        $this->assertStringStartsWith('Please tap one of the options 🙂', self::body($this->last()));
        $this->customer('something');

        $this->assertStringStartsWith('Sure 🙂 Pastory will reply to you here.', self::body($this->last()));
        $this->assertSame(['human', 'stuck'], [$this->chat()->status, $this->chat()->ended_reason]);
        Queue::assertPushed(SendWhatsAppAlert::class, fn ($job) => str_contains($job->fields[0], 'needs you'));

        // And then it stays quiet.
        $count = count($this->sent);
        $this->customer('hello?');
        $this->assertCount($count, $this->sent);
    }

    public function test_asking_for_a_person_or_sending_a_voice_note_goes_to_a_person(): void
    {
        $this->customer('Hi');
        $this->customer('I want to talk to a person');
        $this->assertSame('asked', $this->chat()->ended_reason);
        Queue::assertPushed(SendWhatsAppAlert::class, fn ($job) => $job->fields[0] === 'WhatsApp: Asha Mushi 🌸 wants to talk to you');

        $this->travel(8)->days();
        $this->customer('', type: 'audio');
        $this->assertSame(['human', 'media'], [$this->chat()->status, $this->chat()->ended_reason]);
        $this->assertStringStartsWith("Thanks! I've passed this to Pastory", self::body($this->last()));
    }

    public function test_a_reply_from_a_person_makes_the_assistant_step_aside(): void
    {
        $this->customer('Hi');
        // The assistant's own message coming back as sent changes nothing.
        $this->deliver('message.sent', ['conversationId' => self::CHAT, 'waMessageId' => 'wamid.bot.1', 'status' => 'SENT'])->assertOk();
        app(Processor::class)->run(self::CHAT);
        $this->assertSame('active', $this->chat()->status);

        // Pastory writes from Connect's inbox.
        $this->deliver('message.sent', ['conversationId' => self::CHAT, 'waMessageId' => 'wamid.person.1', 'status' => 'SENT'])->assertOk();
        app(Processor::class)->run(self::CHAT);
        $this->assertSame(['human', 'person_replied'], [$this->chat()->status, $this->chat()->ended_reason]);

        $count = count($this->sent);
        $this->customer('New website', 'svc:website');
        $this->assertCount($count, $this->sent);

        // Typing menu brings the assistant back.
        $this->customer('menu');
        $this->assertStringStartsWith('Welcome back Asha 👋', self::body($this->last()));
    }

    public function test_a_reply_from_the_phone_app_makes_the_assistant_step_aside(): void
    {
        $this->customer('Hi');
        Processor::personRepliedTo('+'.self::CUSTOMER);
        $this->assertSame('human', $this->chat()->status);
    }

    public function test_a_chat_a_person_already_has_gets_no_assistant(): void
    {
        $this->history = [['id' => 'm1', 'direction' => 'OUTBOUND', 'waMessageId' => 'wamid.person.0', 'createdAt' => now()->subDays(2)->toIso8601String()]];
        $this->customer('Hi Pastory, about the invoice');

        $this->assertSame([], $this->sent);
        $this->assertSame(['human', 'existing_chat'], [$this->chat()->status, $this->chat()->ended_reason]);
    }

    public function test_the_owners_number_and_ignored_numbers_never_get_the_assistant(): void
    {
        $this->customer('ok', from: self::OWNER);
        config(['whatsapp_assistant.ignore' => '0700000003']);
        $this->customer('Hi', from: '255700000003');

        $this->assertSame([], $this->sent);
        $this->assertSame(0, WhatsAppBotSession::count());
    }

    public function test_stop_ends_the_chat_until_they_ask_for_the_menu(): void
    {
        $this->customer('Hi');
        $this->customer('STOP');
        $this->assertStringStartsWith("Okay, I won't send more messages.", self::body($this->last()));
        $this->assertSame('stopped', $this->chat()->status);

        $count = count($this->sent);
        $this->customer('website');
        $this->assertCount($count, $this->sent);

        $this->customer('Menu');
        $this->assertSame('active', $this->chat()->status);
        $this->assertSame('list', $this->last()['interactive']['type']);
    }

    public function test_after_a_request_one_note_answers_a_second_message_then_quiet(): void
    {
        $this->customer('I need a logo');
        $this->customer('Logo', 'opt:brand_need:logo');
        $this->customer('This month', 'opt:timeline:month');
        $this->customer('Asha', 'name:profile');
        $this->customer('Send', 'confirm:send');
        $count = count($this->sent);

        $this->customer('Hello, any news?');
        $this->assertCount($count + 1, $this->sent);
        $this->assertStringStartsWith('Pastory has your request', self::body($this->last()));
        $this->customer('Hello??');
        $this->assertCount($count + 1, $this->sent);
        $this->assertSame(1, QuoteRequest::count());
    }

    public function test_the_assistant_hands_over_once_a_chat_has_used_its_messages(): void
    {
        config(['whatsapp_assistant.max_messages' => 3]);
        $this->customer('Hi');
        $this->customer('New website', 'svc:website');
        $this->customer('Online shop', 'opt:website_kind:shop');
        $this->customer('This month', 'opt:timeline:month');

        $this->assertSame(['human', 'limit'], [$this->chat()->status, $this->chat()->ended_reason]);
    }

    // Robustness ---------------------------------------------------------------

    public function test_a_redelivered_or_late_message_gets_no_second_answer(): void
    {
        $this->customer('Hi', id: 'evt_same');
        $this->customer('Hi', id: 'evt_same');
        $this->assertCount(1, $this->sent);

        $this->deliver('message.received', ['conversationId' => self::CHAT, 'from' => self::CUSTOMER, 'type' => 'interactive', 'text' => 'New website',
            'buttonPayload' => 'svc:website'], occurredAt: now()->subHours(2)->toIso8601String())->assertOk();
        app(Processor::class)->run(self::CHAT);
        $this->assertCount(1, $this->sent);
    }

    public function test_a_busy_connect_is_retried_in_order_and_a_refused_reply_does_not_block_the_rest(): void
    {
        $this->sendAnswers = [[503, ['success' => false, 'error' => ['code' => 'INTERNAL_ERROR', 'message' => 'busy']]]];
        try {
            $this->customer('Hi');
            $this->fail('A busy Connect should make the job retry.');
        } catch (\RuntimeException) {
        }
        $row = WhatsAppBotMessage::sole();
        $this->assertSame(['pending', 1], [$row->status, $row->attempts]);
        $this->assertNotNull(WhatsAppBotEvent::first()->processed_at, 'The chat moved on; only the sending waits.');

        app(Processor::class)->run(self::CHAT);
        $this->assertSame('sent', $row->fresh()->status);
        $this->assertSame($row->idempotency_key, end($this->sent)['key']);

        // No credits left: that reply fails, and is not retried for ever.
        $this->sendAnswers = [[402, ['success' => false, 'error' => ['code' => 'NO_MESSAGE_CREDITS', 'message' => 'Buy a message package to start sending.']]]];
        $this->customer('New website', 'svc:website');
        $failed = WhatsAppBotMessage::latest('id')->first();
        $this->assertSame('failed', $failed->status);
        $this->assertStringStartsWith('no_message_credits', $failed->error);
    }

    public function test_a_reminder_goes_once_to_a_customer_who_went_quiet_and_the_chat_closes_later(): void
    {
        $this->customer('Hi');
        $this->customer('New website', 'svc:website');

        $this->travel(119)->minutes();
        $this->artisan('whatsapp:assistant')->assertSuccessful();
        $this->assertSame(0, WhatsAppBotMessage::where('kind', 'remind')->count());

        $this->travel(2)->minutes();
        $this->artisan('whatsapp:assistant')->assertSuccessful();
        app(Processor::class)->run(self::CHAT);
        $this->assertStringStartsWith('Still there? 🙂', self::body($this->last()));
        $this->assertContains('opt:website_kind:shop', self::choices($this->last()));

        $this->travel(3)->hours();
        $this->artisan('whatsapp:assistant')->assertSuccessful();
        $this->assertSame(1, WhatsAppBotMessage::where('kind', 'remind')->count());

        $this->travel(4)->hours();
        $this->artisan('whatsapp:assistant')->assertSuccessful();
        $this->assertSame(['abandoned', 'no_reply'], [$this->chat()->status, $this->chat()->ended_reason]);
        Queue::assertPushed(SendWhatsAppAlert::class, fn ($job) => $job->fields[0] === 'Unfinished WhatsApp chat: Asha Mushi 🌸'
            && str_contains($job->fields[1], 'stopped at: Type'));

        // Tapping the old list later the same day picks the chat up where it was.
        $this->travel(2)->hours();
        $this->customer('Online shop', 'opt:website_kind:shop');
        $this->assertSame(['active', 'timeline'], [$this->chat()->status, $this->chat()->step]);
        $this->assertSame(1, WhatsAppBotSession::count());
    }

    // Work samples ---------------------------------------------------------------

    /** A sample row (the assistant only needs its link, not the file). */
    private function sample(string $group, array $attributes = []): WorkSample
    {
        $n = WorkSample::count() + 1;

        return WorkSample::create([
            'group' => $group, 'kind' => 'image', 'path' => "work-samples/$n.jpg", 'name' => "$group-$n.jpg", 'mime' => 'image/jpeg',
            'bytes' => 1000, 'sha256' => hash('sha256', "sample-$n"), 'position' => $n, 'visible' => true, ...$attributes,
        ]);
    }

    /** @return list<array<string, mixed>> the last $count messages sent */
    private function lastSent(int $count): array
    {
        return array_slice(array_column($this->sent, 'content'), -$count);
    }

    public function test_a_design_pick_gets_a_few_samples_of_that_kind_in_order_then_the_next_question_once_per_chat(): void
    {
        Sleep::fake();
        config(['whatsapp_assistant.max_messages' => 40]);
        $logos = [
            $this->sample('logo', ['caption_en' => 'Logo for a bakery', 'caption_sw' => 'Logo ya duka la mikate']),
            $this->sample('logo'),
            $this->sample('logo', ['visible' => false]),
            $this->sample('logo', ['last_failed_at' => now(), 'last_error' => '(#131053) Media upload error']),
            $this->sample('logo', ['kind' => 'video', 'mime' => 'video/mp4', 'path' => 'work-samples/v.mp4']),
            $this->sample('logo'),
            $this->sample('logo'),
        ];
        $social = $this->sample('social', ['caption_en' => 'Posts for a gym']);

        $this->customer('I need a logo');
        $this->assertSame('brand_need', $this->chat()->step);
        $this->assertContains('opt:brand_need:motion', self::choices($this->last()));
        $this->customer('Logo', 'opt:brand_need:logo');

        // The first three it can send, in order: not the hidden one, the one WhatsApp could not
        // fetch, or the video (Connect sends no video messages yet). Then the next question.
        $sent = $this->lastSent(4);
        $this->assertSame([$logos[0]->link(), $logos[1]->link(), $logos[5]->link()], array_column(array_slice($sent, 0, 3), 'link'));
        $this->assertSame(['image', 'image', 'image'], array_column(array_slice($sent, 0, 3), 'type'));
        $this->assertSame(rtrim(config('app.url'), '/').'/media/work/'.$logos[0]->id.'-'.substr($logos[0]->sha256, 0, 16).'.jpg', $sent[0]['link']);
        $this->assertSame('Logo for a bakery', $sent[0]['caption']);
        $this->assertArrayNotHasKey('caption', $sent[1]);
        $this->assertSame('More of our work: https://pastatrade101.com/#graphics', $sent[2]['caption']);
        $this->assertSame(['opt:timeline:month', 'opt:timeline:quarter', 'opt:timeline:exploring'], self::choices($sent[3]));
        $this->assertSame(['sample', 'sample', 'sample', 'question'], WhatsAppBotMessage::orderByDesc('id')->take(4)->pluck('kind')->reverse()->values()->all());
        // The question waited for the photos, which WhatsApp downloads first.
        Sleep::assertSequence([Sleep::for(5)->seconds()]);

        // Changing the answer to the same kind sends nothing again.
        $this->customer('This month', 'opt:timeline:month');
        $this->customer('Asha', 'name:profile');
        $this->customer('Change', 'confirm:change');
        $this->customer('Need', 'change:brand_need');
        $before = count($this->sent);
        $this->customer('Logo', 'opt:brand_need:logo');
        $this->assertCount($before + 1, $this->sent);
        $this->assertStringStartsWith('Here is your request', self::body($this->last()));

        // Another kind: its own samples, then the summary.
        $this->customer('Change', 'confirm:change');
        $this->customer('Need', 'change:brand_need');
        $this->customer('Social', 'opt:brand_need:social');
        [$photo, $summary] = $this->lastSent(2);
        $this->assertSame([$social->link(), "Posts for a gym\n\nMore of our work: https://pastatrade101.com/#graphics"], [$photo['link'], $photo['caption']]);
        $this->assertStringStartsWith('Here is your request', self::body($summary));

        // Starting again from the menu: still none twice in this chat.
        $this->customer('menu');
        $this->customer('Graphics & motion design', 'svc:branding');
        $before = count($this->sent);
        $this->customer('Logo', 'opt:brand_need:logo');
        $this->assertCount($before + 1, $this->sent);
        $this->assertSame(4, WhatsAppBotMessage::where('kind', 'sample')->count());
    }

    public function test_a_pick_with_nothing_to_show_carries_on_as_before_and_videos_wait_for_connect(): void
    {
        Sleep::fake();
        config(['whatsapp_assistant.max_messages' => 40]);
        $this->sample('flyers', ['visible' => false]);
        $video = $this->sample('motion', ['kind' => 'video', 'mime' => 'video/mp4', 'path' => 'work-samples/m.mp4', 'caption_en' => 'Reel for a salon']);

        $this->customer('I need flyers');
        $this->customer('Flyers & posters', 'opt:brand_need:flyers');
        $this->assertSame(['opt:timeline:month', 'opt:timeline:quarter', 'opt:timeline:exploring'], self::choices($this->last()));

        $this->customer('menu');
        $this->customer('Graphics', 'svc:branding');
        $this->customer('Motion & video ads', 'opt:brand_need:motion');
        $this->assertSame('timeline', $this->chat()->step);
        $this->assertSame(0, WhatsAppBotMessage::where('kind', 'sample')->count());
        Sleep::assertNeverSlept();

        // Once Connect sends videos (WHATSAPP_ASSISTANT_VIDEOS=on), the video goes out as one.
        config(['whatsapp_assistant.samples_videos' => true]);
        $this->customer('menu');
        $this->customer('Graphics', 'svc:branding');
        $this->customer('Motion & video ads', 'opt:brand_need:motion');
        $this->assertSame(['type' => 'video', 'link' => $video->link(), 'caption' => "Reel for a salon\n\nMore of our work: https://pastatrade101.com/#graphics"], $this->lastSent(2)[0]);
        $this->assertStringEndsWith('.mp4', $video->link());
    }

    public function test_asking_to_see_the_work_sends_a_few_samples_then_the_link(): void
    {
        Sleep::fake();
        $logo = $this->sample('logo', ['caption_en' => 'A logo', 'caption_sw' => 'Nembo']);
        $logo2 = $this->sample('logo');
        $flyer = $this->sample('flyers', ['caption_en' => 'A flyer']);
        $social = $this->sample('social');
        $kit = $this->sample('kit');

        // In the first message, in Kiswahili: one of each kind in the list's order, then the welcome.
        $this->customer('Habari, naomba kuona kazi zenu');
        $first = array_column($this->sent, 'content');
        $this->assertCount(4, $first);
        $this->assertSame([$logo->link(), $flyer->link(), $social->link()], array_column(array_slice($first, 0, 3), 'link'));
        $this->assertSame('Nembo', $first[0]['caption']);
        // No Kiswahili caption: the English one.
        $this->assertSame('A flyer', $first[1]['caption']);
        $this->assertArrayNotHasKey('caption', $first[2]);
        $this->assertStringContainsString('Tazama kazi zetu hapa: https://pastatrade101.com/#work', self::body($first[3]));
        $this->assertSame('list', $first[3]['interactive']['type']);

        // Asked again: only ones this chat has not had, then the same question again.
        $this->customer('portfolio');
        $again = $this->lastSent(3);
        $this->assertSame([$logo2->link(), $kit->link()], array_column(array_slice($again, 0, 2), 'link'));
        $this->assertStringStartsWith('Tazama kazi zetu hapa', self::body($again[2]));
        $this->assertSame('menu', $this->chat()->step);

        // Nothing left to show: just the answer.
        $this->customer('portfolio');
        $this->assertSame(5, WhatsAppBotMessage::where('kind', 'sample')->count());
    }

    public function test_samples_never_crowd_out_the_questions_still_to_come(): void
    {
        Sleep::fake();
        config(['whatsapp_assistant.max_messages' => 7]);
        foreach (range(1, 3) as $n) {
            $this->sample('logo');
        }
        $this->customer('I need a logo');
        $this->customer('Logo', 'opt:brand_need:logo');

        // One message used, timeline + name + confirm + thanks to come: two samples fit.
        $this->assertSame(2, WhatsAppBotMessage::where('kind', 'sample')->count());
        $this->customer('This month', 'opt:timeline:month');
        $this->customer('Asha', 'name:profile');
        $this->customer('Send', 'confirm:send');
        $this->assertSame('submitted', $this->chat()->status);
    }

    public function test_a_sample_whatsapp_could_not_fetch_is_set_aside_until_it_is_cleared(): void
    {
        Sleep::fake();
        $a = $this->sample('logo');
        $b = $this->sample('logo');
        $c = $this->sample('logo');
        $this->customer('I need a logo');
        $this->customer('Logo', 'opt:brand_need:logo');
        $rows = WhatsAppBotMessage::where('kind', 'sample')->orderBy('id')->get();
        $failed = fn (WhatsAppBotMessage $row, string $code, string $why) => $this->deliver('message.failed', [
            'conversationId' => self::CHAT, 'waMessageId' => $row->wa_message_id, 'status' => 'failed', 'errorCode' => $code, 'errorMessage' => $why,
        ])->assertOk();

        // The customer's phone could not take it: not the file's fault.
        $failed($rows[0], '131026', 'Message undeliverable');
        app(Processor::class)->run(self::CHAT);
        $this->assertNull($a->fresh()->last_failed_at);
        $this->assertSame('failed', $rows[0]->fresh()->status);

        // WhatsApp could not download the file: kept on the sample, which is not sent again.
        $failed($rows[1], '131053', 'Media upload error');
        app(Processor::class)->run(self::CHAT);
        $this->assertNotNull($b->fresh()->last_failed_at);
        $this->assertStringContainsString('Media upload error', $b->fresh()->last_error);
        $this->assertSame([$a->id, $c->id], WorkSample::query()->sendable()->orderBy('id')->pluck('id')->all());

        // Connect refusing a sample outright when sending counts too.
        $d = $this->sample('flyers');
        $this->sendAnswers = [[400, ['success' => false, 'error' => ['code' => 'WHATSAPP_ERROR', 'message' => '(#131053) Media upload error: the file could not be downloaded']]]];
        $this->customer('portfolio');
        $this->assertNotNull($d->fresh()->last_failed_at);
        // No credits left is not the file's fault.
        $e = $this->sample('social');
        $this->sendAnswers = [[402, ['success' => false, 'error' => ['code' => 'NO_MESSAGE_CREDITS', 'message' => 'Buy a message package to start sending.']]]];
        $this->customer('examples');
        $this->assertNull($e->fresh()->last_failed_at);
    }

    // The admin ----------------------------------------------------------------

    public function test_the_admin_shows_each_chat_how_it_converted_and_what_is_set_up(): void
    {
        $this->customer('I need a logo');
        $this->customer('Logo', 'opt:brand_need:logo');
        $this->customer('This month', 'opt:timeline:month');
        $this->customer('Asha', 'name:profile');
        $this->customer('Send', 'confirm:send');
        $session = $this->chat();
        $admin = User::factory()->create(['is_admin' => true]);

        $this->get('/admin/whatsapp')->assertRedirect();
        $this->actingAs($admin)->get('/admin/whatsapp')->assertOk()->assertInertia(fn (Assert $page) => $page
            ->component('Admin/WhatsApp')
            ->where('stats.chats', 1)
            ->where('stats.requests', 1)
            ->where('stats.hot', 1)
            ->where('stats.services.0.label', 'Graphics & motion design')
            ->where('setup.on', true)
            ->where('setup.webhook', true)
            ->where('setup.alerts', true)
            ->where('chats.rows.0.name', 'Asha Mushi')
            ->where('chats.rows.0.phone', '+'.self::CUSTOMER)
            ->where('chats.rows.0.status', 'submitted')
            ->where('chats.rows.0.answers.1', ['label' => 'Need', 'value' => 'Logo'])
            ->where('chats.rows.0.can_release', true));

        // The alert's link opens that one chat.
        $this->actingAs($admin)->get('/admin/whatsapp?lead='.$session->id)->assertInertia(fn (Assert $page) => $page->where('chats.total', 1));

        // In quote requests, with the chat instead of an e-mail.
        $this->actingAs($admin)->get('/admin/quotes?delivery=whatsapp')->assertOk()->assertInertia(fn (Assert $page) => $page
            ->where('quotes.total', 1)
            ->where('quotes.rows.0.source', 'whatsapp')
            ->where('quotes.rows.0.summary', 'Graphics & motion design · Logo · This month')
            ->where('quotes.rows.0.chat', 'https://wa.me/'.self::CUSTOMER));
        $this->actingAs($admin)->get('/admin')->assertOk();

        // Letting the assistant answer again: the next message starts a new chat, even after a person wrote lately.
        $this->actingAs($admin)->post('/admin/whatsapp/'.$session->id.'/release')->assertRedirect();
        $this->history = [['id' => 'm1', 'direction' => 'OUTBOUND', 'waMessageId' => 'wamid.person.0', 'createdAt' => now()->toIso8601String()]];
        $this->customer('Hi again');
        $this->assertSame(['active', 'menu'], [$this->chat()->status, $this->chat()->step]);
        $this->assertStringStartsWith('Welcome back Asha 👋', self::body($this->last()));
    }

    public function test_the_public_pages_get_the_floating_whatsapp_button_and_its_message_starts_the_seo_questions(): void
    {
        config(['seo.contact.chat' => '']);
        $this->get('/')->assertOk()->assertInertia(fn (Assert $page) => $page->where('chat', null));

        config(['seo.contact.chat' => '0700 000 001']);
        $this->get('/')->assertInertia(fn (Assert $page) => $page
            ->where('chat.phone', '+255 700 000 001')
            ->where('chat.href', 'https://wa.me/255700000001?text=Hello%20Pastatrade101%2C%20I%20need%20help%20with%20my%20website%20SEO.'));

        // The ready message names SEO, so the assistant skips the menu and asks for the site.
        $this->customer((string) config('seo.contact.chat_text'));
        $this->assertSame(['seo', 'site'], [$this->chat()->answer('service'), $this->chat()->step]);
    }

    // The words ----------------------------------------------------------------

    public function test_every_title_fits_whatsapps_limits_in_both_languages(): void
    {
        foreach (Script::LANGUAGES as $lang) {
            $copy = config("whatsapp_assistant.copy.$lang");
            foreach ($copy['services'] as $key => [$title, $description]) {
                $this->assertLessThanOrEqual(Script::ROW_TITLE, mb_strlen($title), "$lang service $key");
                $this->assertLessThanOrEqual(Script::ROW_DESCRIPTION, mb_strlen($description), "$lang service $key");
            }
            foreach (['human_row', 'language_row'] as $row) {
                $this->assertLessThanOrEqual(Script::ROW_TITLE, mb_strlen($copy[$row][0]), "$lang $row");
            }
            foreach (['menu_button', 'menu_section', 'menu_more'] as $key) {
                $this->assertLessThanOrEqual(Script::LIST_BUTTON, mb_strlen($copy[$key]), "$lang $key");
            }
            $this->assertLessThanOrEqual(Script::FOOTER, mb_strlen($copy['footer']), "$lang footer");
            foreach (config('whatsapp_assistant.steps') as $step => $def) {
                $this->assertArrayHasKey($step, $copy['steps'], "$lang has no words for $step");
                foreach ($def['options'] ?? [] as $option) {
                    $title = $copy['steps'][$step]['options'][$option] ?? null;
                    $this->assertNotNull($title, "$lang $step.$option");
                    $max = $def['type'] === 'list' ? Script::ROW_TITLE : Script::BUTTON_TITLE;
                    $this->assertLessThanOrEqual($max, mb_strlen(is_array($title) ? $title[0] : $title), "$lang $step.$option");
                    if (is_array($title)) {
                        $this->assertLessThanOrEqual(Script::ROW_DESCRIPTION, mb_strlen($title[1]), "$lang $step.$option description");
                    }
                }
            }
            foreach ($copy['steps']['confirm']['options'] as $key => $title) {
                $this->assertLessThanOrEqual(Script::BUTTON_TITLE, mb_strlen($title), "$lang confirm.$key");
            }
            $this->assertLessThanOrEqual(Script::BUTTON_TITLE, mb_strlen($copy['steps']['site']['skip']), "$lang site.skip");
            foreach (config('whatsapp_assistant.services') as $service => $steps) {
                $this->assertArrayHasKey($service, $copy['pitch'], "$lang pitch $service");
            }
        }
    }

    public function test_reading_names_addresses_and_languages(): void
    {
        $this->assertSame('Asha', Script::firstName('asha M. 🌸'));
        $this->assertNull(Script::firstName('🌸🌸'));
        $this->assertSame('Juma Traders', Conversation::cleanName('  juma   Traders 😀 '));
        $this->assertNull(Conversation::cleanName('www.spam.com'));
        $this->assertNull(Conversation::cleanName('12345'));
        $this->assertSame('example.co.tz', Conversation::addressIn('my site is example.co.tz.'));
        $this->assertNull(Conversation::addressIn('I have no site'));
        $this->assertSame('sw', Script::detectLanguage('Mambo, naomba msaada'));
        $this->assertSame('en', Script::detectLanguage('Hello, I need help'));
        $this->assertSame('Pastatrade101 can build…', Script::cut('Pastatrade101 can build a website', 26));
    }
}
