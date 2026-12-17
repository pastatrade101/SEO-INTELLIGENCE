<?php

namespace Tests\Feature;

use App\Connect\Connect;
use App\Jobs\SendWhatsAppAlert;
use App\Mailbox\Push;
use App\Models\AppToken;
use App\Models\MailAccount;
use App\Models\MailMessage;
use App\Models\QuoteRequest;
use App\Models\Review;
use App\Models\Scan;
use App\Models\User;
use App\Services\CheckAlerts;
use App\Services\WhatsAppAlerts;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\Queue;
use RuntimeException;
use Tests\TestCase;

/**
 * WhatsApp on the portal, through Makutano Connect (docs/whatsapp.md): the
 * phone app's Chats tab, in the shapes the app already reads from Zamunda,
 * behind SITE_APP_WHATSAPP; and every portal alert, also by WhatsApp to the
 * owner's number as an approved template, queued and retried.
 */
class WhatsAppTest extends TestCase
{
    use RefreshDatabase;

    private const CONNECT = 'connect.test/api/v1';

    private const CHAT_A = '0b8a3c1e-1f2d-4c5b-8a9e-0d1c2b3a4f51';

    private const CHAT_B = '0b8a3c1e-1f2d-4c5b-8a9e-0d1c2b3a4f52';

    private const CHAT_C = '0b8a3c1e-1f2d-4c5b-8a9e-0d1c2b3a4f53';

    /** Test numbers only: the owner's number lives in the server's .env. */
    private const NUMBER = '255700000001';

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'mailbox.connect' => ['url' => 'https://connect.test', 'key' => 'mk_test_portal', 'whatsapp' => true],
            'mailbox.whatsapp_alerts' => ['to' => '', 'template' => '', 'language' => 'en', 'events' => 'check,mail,quote,review', 'max_per_hour' => 20],
        ]);
        Http::preventStrayRequests();
    }

    private function token(): string
    {
        return AppToken::issue(User::factory()->create(['is_admin' => true]), 'Phone')[1];
    }

    private static function ok(mixed $data): array
    {
        return ['success' => true, 'data' => $data];
    }

    private static function chat(string $id, ?string $first, ?string $phone, bool $open = true, int $unread = 0): array
    {
        return [
            'id' => $id, 'externalId' => $phone, 'isOpen' => $open, 'lastMessageAt' => '2026-12-16T10:00:00.000Z', 'unreadCount' => $unread,
            'createdAt' => '2026-12-01T08:00:00.000Z', 'updatedAt' => '2026-12-16T10:00:01.000Z',
            'customer' => ['id' => 'cust-'.$id, 'firstName' => $first, 'lastName' => $first === null ? null : 'Mushi', 'whatsappPhone' => $phone],
        ];
    }

    private static function message(string $id, string $direction, ?string $body, string $createdAt, string $type = 'text', ?string $by = null, string $status = 'DELIVERED'): array
    {
        return ['id' => $id, 'direction' => $direction, 'status' => $status, 'type' => $type, 'body' => $body, 'fromAddress' => null, 'toAddress' => null,
            'errorCode' => null, 'errorMessage' => null, 'sentByUserId' => $by, 'createdAt' => $createdAt];
    }

    /** @return list<Request> */
    private function sent(string $path): array
    {
        return collect(Http::recorded())->map(fn ($r) => $r[0])->filter(fn (Request $r) => str_contains($r->url(), $path))->values()->all();
    }

    private function alertsOn(string $to = '0700000001', string $template = 'portal_alert'): void
    {
        config(['mailbox.whatsapp_alerts.to' => $to, 'mailbox.whatsapp_alerts.template' => $template]);
    }

    // ── The switch ─────────────────────────────────────────────────────────

    public function test_off_the_app_sees_no_chats_and_phones_ask_for_no_chat_alerts(): void
    {
        config(['mailbox.connect.whatsapp' => false]);
        $token = $this->token();
        $this->withToken($token)->getJson('/api/auth/me')->assertOk()->assertJsonPath('data.permissions', ['mail.view', 'mail.send', 'checks.view']);
        $this->assertNotContains('chats', Push::topics());

        // Off, or without a key, the chat routes answer as "not linked" and never call Connect.
        $this->withToken($token)->getJson('/api/whatsapp/connection')->assertOk()->assertJsonPath('data', [
            'source' => 'makutano_connect', 'connected' => false, 'unavailable_reason' => Connect::NOT_LINKED, 'webhook_ready' => false, 'account' => null,
        ]);
        $this->withToken($token)->getJson('/api/whatsapp/conversations')->assertOk()->assertExactJson(['success' => true, 'message' => 'OK', 'data' => []]);
        $this->withToken($token)->getJson('/api/whatsapp/templates')->assertOk()->assertJsonPath('data', []);
        $this->withToken($token)->getJson('/api/whatsapp/conversations/'.self::CHAT_A)->assertNotFound();
        $this->withToken($token)->postJson('/api/whatsapp/send', ['to' => self::NUMBER, 'body' => 'Hi'])->assertStatus(409)
            ->assertJsonPath('errors.0.code', 'not_linked');
        $this->withToken($token)->postJson('/api/whatsapp/conversations/'.self::CHAT_A.'/read')->assertOk();
        $this->assertCount(0, Http::recorded());
    }

    public function test_on_the_app_gets_the_chats_tab_its_reply_box_and_chat_alerts(): void
    {
        Http::fake([self::CONNECT.'/site-app/devices' => Http::response(self::ok(['topics' => ['mail', 'enquiries', 'chats']]))]);
        $token = $this->token();
        $this->withToken($token)->getJson('/api/auth/me')->assertOk()
            ->assertJsonPath('data.permissions', ['mail.view', 'mail.send', 'checks.view', 'ai_conversations.view', 'ai_conversations.handoff']);
        $this->withToken($token)->postJson('/api/devices', ['token' => 'fcm-token', 'platform' => 'android'])->assertOk();
        $this->assertSame(['mail', 'enquiries', 'chats'], $this->sent('/site-app/devices')[0]['topics']);
    }

    // ── The chat routes ────────────────────────────────────────────────────

    public function test_the_connection_reads_as_the_app_expects(): void
    {
        Http::fake([self::CONNECT.'/whatsapp/connection' => Http::response(self::ok(['connected' => true, 'connection' => [
            'status' => 'CONNECTED', 'displayPhoneNumber' => '+255 700 000 001', 'businessName' => 'Pastatrade101', 'connectedAt' => '2026-12-10T09:00:00.000Z',
            'lastWebhookAt' => null, 'lastSuccessfulSendAt' => '2026-12-16T09:00:00.000Z', 'lastErrorAt' => null, 'lastErrorCode' => null,
        ]]))]);
        $token = $this->token();
        $account = [
            'display_phone_number' => '+255 700 000 001', 'verified_name' => 'Pastatrade101', 'status' => 'connected', 'status_detail' => null,
            'connected_at' => '2026-12-10T09:00:00.000Z', 'last_verified_at' => '2026-12-16T09:00:00.000Z', 'token_source' => 'makutano_connect',
        ];
        $this->withToken($token)->getJson('/api/whatsapp/connection')->assertOk()->assertJsonPath('data', [
            'source' => 'makutano_connect', 'connected' => true, 'unavailable_reason' => null, 'webhook_ready' => true, 'account' => $account,
        ]);
        $this->withToken($token)->postJson('/api/whatsapp/connection/test')->assertOk()
            ->assertJsonPath('data.ok', true)->assertJsonPath('data.reason', null)
            ->assertJsonPath('data.display_phone_number', '+255 700 000 001')->assertJsonPath('data.verified_name', 'Pastatrade101')
            ->assertJsonPath('data.connection.account', $account);
        $this->assertSame('Bearer mk_test_portal', $this->sent('/whatsapp/connection')[0]->header('Authorization')[0]);
    }

    public function test_the_inbox_lists_chats_with_previews_and_searches_by_name_or_number(): void
    {
        Http::fake([
            self::CONNECT.'/conversations?*' => Http::response(self::ok([
                self::chat(self::CHAT_A, 'Amina', '255700000011', true, 2),
                self::chat(self::CHAT_B, null, '255700000022'),
                self::chat(self::CHAT_C, 'Baraka', '255700000033', false),
            ])),
            self::CONNECT.'/conversations/'.self::CHAT_A.'/messages*' => Http::response(self::ok([self::message('m1', 'INBOUND', 'Habari, bei gani?', '2026-12-16T10:00:00.000Z')])),
            self::CONNECT.'/conversations/'.self::CHAT_B.'/messages*' => Http::response(self::ok([self::message('m2', 'OUTBOUND', null, '2026-12-16T09:00:00.000Z', 'template')])),
            // A preview that cannot be read is null; it never fails the list.
            self::CONNECT.'/conversations/'.self::CHAT_C.'/messages*' => Http::response(['success' => false, 'error' => ['code' => 'INTERNAL', 'message' => 'x']], 500),
        ]);
        $token = $this->token();

        $list = $this->withToken($token)->getJson('/api/whatsapp/conversations')->assertOk()->json('data');
        $this->assertCount(3, $list);
        $this->assertSame([
            'id' => self::CHAT_A, 'visitor_name' => 'Amina Mushi', 'visitor_phone' => '255700000011', 'visitor_country' => null,
            'handoff_state' => 'HUMAN_ACTIVE', 'ai_enabled' => false, 'assigned_to' => null, 'assigned_to_name' => null,
            'booking_request_id' => null, 'conversation_summary' => null, 'updated_at' => '2026-12-16T10:00:00.000Z', 'agent_last_read_at' => null,
            'last_message' => ['content' => 'Habari, bei gani?', 'role' => 'user', 'created_at' => '2026-12-16T10:00:00.000Z'],
            'unread_count' => 2,
        ], $list[0]);
        $this->assertSame([null, ['content' => '[Template message]', 'role' => 'assistant', 'created_at' => '2026-12-16T09:00:00.000Z'], 'RESOLVED', null],
            [$list[1]['visitor_name'], $list[1]['last_message'], $list[2]['handoff_state'], $list[2]['last_message']]);
        $this->assertStringContainsString('limit=1', $this->sent('/conversations/'.self::CHAT_A.'/messages')[0]->url());

        $ids = fn (string $q) => array_column($this->withToken($token)->getJson('/api/whatsapp/conversations?'.$q)->assertOk()->json('data'), 'id');
        $this->assertSame([self::CHAT_C], $ids('search=bara'));
        $this->assertSame([self::CHAT_B], $ids('search=%2B255%20700%20000%20022'));
        $this->assertSame([], $ids('search=22'), 'fewer than 3 digits never match a number');

        $ids('state=RESOLVED');
        $ids('state=HUMAN_ACTIVE');
        $lists = array_map(fn (Request $r) => $r->url(), array_values(array_filter($this->sent('/conversations?'), fn (Request $r) => ! str_contains($r->url(), '/messages'))));
        $this->assertStringNotContainsString('open=', $lists[0]);
        $this->assertStringContainsString('open=false', $lists[4]);
        $this->assertStringContainsString('open=true', $lists[5]);
        $this->assertStringContainsString('limit=60', $lists[0]);
    }

    public function test_a_chat_reads_with_its_messages_and_the_24_hour_window(): void
    {
        $recent = now()->subHours(2)->utc()->format('Y-m-d\TH:i:s.v\Z');
        Http::fake([
            self::CONNECT.'/conversations?*' => Http::response(self::ok([self::chat(self::CHAT_A, 'Amina', '255700000011')])),
            self::CONNECT.'/conversations/'.self::CHAT_A.'/messages*' => Http::response(self::ok([
                self::message('m1', 'INBOUND', 'Habari', $recent),
                self::message('m2', 'OUTBOUND', 'Karibu!', $recent, 'text', 'user-7', 'READ'),
                self::message('m3', 'OUTBOUND', null, $recent, 'image', null, 'FAILED'),
            ])),
        ]);
        $token = $this->token();

        $data = $this->withToken($token)->getJson('/api/whatsapp/conversations/'.self::CHAT_A)->assertOk()->json('data');
        $this->assertSame(['conversation', 'messages', 'notes', 'session_window_open', 'contact', 'lead', 'tour'], array_keys($data));
        $this->assertSame([[], true, ['blocked' => false], null, null], [$data['notes'], $data['session_window_open'], $data['contact'], $data['lead'], $data['tour']]);
        $this->assertSame(['role' => 'assistant', 'content' => '[image message]'], ['role' => $data['conversation']['last_message']['role'], 'content' => $data['conversation']['last_message']['content']]);
        $this->assertSame(['id' => 'm2', 'role' => 'agent', 'content' => 'Karibu!', 'created_at' => $recent, 'media' => null,
            'delivery' => ['status' => 'read', 'error_message' => null, 'skipped_reason' => null, 'direction' => 'outbound']], $data['messages'][1]);
        $this->assertSame(['user', 'inbound'], [$data['messages'][0]['role'], $data['messages'][0]['delivery']['direction']]);

        // An id that is not a UUID is not looked up; an unknown one is not found.
        $calls = count(Http::recorded());
        $this->withToken($token)->getJson('/api/whatsapp/conversations/not-a-chat')->assertNotFound()->assertJsonPath('errors.0.code', 'not_found');
        $this->assertCount($calls, Http::recorded());
        $this->withToken($token)->getJson('/api/whatsapp/conversations/'.self::CHAT_B)->assertNotFound();
    }

    private const MSG_IN = '6f1d2c3b-4a59-4e6f-8a7b-9c0d1e2f3a41';

    private const MSG_OUT = '6f1d2c3b-4a59-4e6f-8a7b-9c0d1e2f3a42';

    private const MSG_DOC = '6f1d2c3b-4a59-4e6f-8a7b-9c0d1e2f3a43';

    public function test_a_chat_message_carries_its_photo_or_file_for_the_app(): void
    {
        $at = now()->subHour()->utc()->format('Y-m-d\TH:i:s.v\Z');
        Http::fake([
            self::CONNECT.'/conversations?*' => Http::response(self::ok([self::chat(self::CHAT_A, 'Amina', '255700000011')])),
            self::CONNECT.'/conversations/'.self::CHAT_A.'/messages*' => Http::response(self::ok([
                self::message(self::MSG_IN, 'INBOUND', null, $at, 'image') + ['media' => ['type' => 'image', 'mimeType' => 'image/jpeg', 'caption' => 'Logo yetu', 'filename' => null, 'link' => null]],
                self::message(self::MSG_OUT, 'OUTBOUND', 'Our work', $at, 'image') + ['media' => ['type' => 'image', 'mimeType' => null, 'caption' => 'Our work', 'filename' => null, 'link' => 'https://seo.example/media/work/8-24225e2efaa53429.jpg']],
                self::message(self::MSG_DOC, 'INBOUND', null, $at, 'document') + ['media' => ['type' => 'document', 'mimeType' => 'application/pdf', 'caption' => null, 'filename' => 'brief.pdf', 'link' => null]],
                self::message('m-text', 'INBOUND', 'Habari', $at) + ['media' => null],
                // Not a Connect id: nothing to fetch it by.
                self::message('m-odd', 'INBOUND', null, $at, 'image') + ['media' => ['type' => 'image', 'link' => null]],
            ])),
        ]);

        $messages = $this->withToken($this->token())->getJson('/api/whatsapp/conversations/'.self::CHAT_A)->assertOk()->json('data.messages');
        $this->assertSame(['type' => 'image', 'url' => route('app.whatsapp.media', ['id' => self::MSG_IN]), 'mime_type' => 'image/jpeg', 'caption' => 'Logo yetu', 'filename' => null], $messages[0]['media']);
        $this->assertStringEndsWith('/api/whatsapp/messages/'.self::MSG_IN.'/media', $messages[0]['media']['url']);
        // What the business sent opens from its public link, without the app's sign-in.
        $this->assertSame('https://seo.example/media/work/8-24225e2efaa53429.jpg', $messages[1]['media']['url']);
        $this->assertSame(['document', 'application/pdf', 'brief.pdf'], [$messages[2]['media']['type'], $messages[2]['media']['mime_type'], $messages[2]['media']['filename']]);
        $this->assertSame([null, null], [$messages[3]['media'], $messages[4]['media']]);
        // The words stay as before; the app puts "[image message]" aside when a photo shows.
        $this->assertSame('[image message]', $messages[0]['content']);
    }

    public function test_the_app_gets_a_customers_photo_through_the_portal(): void
    {
        Http::fake([self::CONNECT.'/whatsapp/messages/'.self::MSG_IN.'/media' => Http::response('JPEG-BYTES', 200, ['Content-Type' => 'image/jpeg', 'Content-Length' => '10', 'Content-Disposition' => 'inline'])]);
        $token = $this->token();

        $res = $this->withToken($token)->get('/api/whatsapp/messages/'.self::MSG_IN.'/media');
        $res->assertOk();
        $this->assertSame('JPEG-BYTES', $res->streamedContent());
        $this->assertSame(['image/jpeg', 'inline', 'nosniff', '10'], [$res->headers->get('Content-Type'), $res->headers->get('Content-Disposition'), $res->headers->get('X-Content-Type-Options'), $res->headers->get('Content-Length')]);
        $this->assertStringContainsString('sandbox', (string) $res->headers->get('Content-Security-Policy'));
        $this->assertStringContainsString('no-store', (string) $res->headers->get('Cache-Control'));
        $this->assertSame('Bearer mk_test_portal', $this->sent('/media')[0]->header('Authorization')[0]);

        // Only the app's admins; an id that is not Connect's is never asked for.
        $this->withoutToken()->get('/api/whatsapp/messages/'.self::MSG_IN.'/media')->assertUnauthorized();
        $calls = count(Http::recorded());
        $this->withToken($token)->get('/api/whatsapp/messages/not-a-message/media')->assertNotFound();
        $this->assertCount($calls, Http::recorded());
    }

    public function test_a_file_that_is_not_a_photo_downloads_and_connect_errors_reach_the_app(): void
    {
        Http::fake([
            self::CONNECT.'/whatsapp/messages/'.self::MSG_DOC.'/media' => Http::response('%PDF-1.7', 200, ['Content-Type' => 'application/pdf', 'Content-Disposition' => 'attachment; filename="brief.pdf"']),
            self::CONNECT.'/whatsapp/messages/'.self::MSG_OUT.'/media' => Http::response('<svg/>', 200, ['Content-Type' => 'image/svg+xml; charset=utf-8', 'Content-Disposition' => 'inline']),
            self::CONNECT.'/whatsapp/messages/'.self::MSG_IN.'/media' => Http::response(['success' => false, 'error' => ['code' => 'NOT_FOUND', 'message' => 'WhatsApp no longer has this file.']], 404),
        ]);
        $token = $this->token();

        $pdf = $this->withToken($token)->get('/api/whatsapp/messages/'.self::MSG_DOC.'/media')->assertOk();
        $this->assertSame(['application/pdf', 'attachment; filename="brief.pdf"', '%PDF-1.7'], [$pdf->headers->get('Content-Type'), $pdf->headers->get('Content-Disposition'), $pdf->streamedContent()]);
        // An SVG could run script: it downloads, never opens in place.
        $svg = $this->withToken($token)->get('/api/whatsapp/messages/'.self::MSG_OUT.'/media')->assertOk();
        $this->assertSame(['image/svg+xml', 'attachment'], [$svg->headers->get('Content-Type'), $svg->headers->get('Content-Disposition')]);

        $this->withToken($token)->getJson('/api/whatsapp/messages/'.self::MSG_IN.'/media')->assertNotFound()
            ->assertJsonPath('errors.0.code', 'not_found')->assertJsonPath('message', 'WhatsApp no longer has this file.');

        $other = '6f1d2c3b-4a59-4e6f-8a7b-9c0d1e2f3a49';
        Http::fake([self::CONNECT.'/whatsapp/messages/'.$other.'/media' => Http::response(['success' => false, 'error' => ['code' => 'UNAUTHORIZED', 'message' => 'Bad key']], 401)]);
        // A key Connect refuses is this server's problem: 502, so the app does not sign out.
        $this->withToken($token)->getJson('/api/whatsapp/messages/'.$other.'/media')->assertStatus(502)->assertJsonPath('errors.0.code', 'connect_refused');
    }

    public function test_a_file_the_business_sent_is_fetched_from_its_link_without_the_key(): void
    {
        Http::fake([
            self::CONNECT.'/whatsapp/messages/'.self::MSG_OUT.'/media' => Http::response('', 302, ['Location' => 'https://cdn.example/work/flyer.jpg']),
            'cdn.example/work/flyer.jpg' => Http::response('FLYER', 200, ['Content-Type' => 'image/jpeg']),
        ]);

        $res = $this->withToken($this->token())->get('/api/whatsapp/messages/'.self::MSG_OUT.'/media')->assertOk();
        $this->assertSame(['FLYER', 'image/jpeg'], [$res->streamedContent(), $res->headers->get('Content-Type')]);
        $this->assertSame([], $this->sent('cdn.example')[0]->header('Authorization'));

        // A link that is not https is not followed.
        Http::fake([self::CONNECT.'/whatsapp/messages/'.self::MSG_DOC.'/media' => Http::response('', 302, ['Location' => 'http://10.0.0.5/secret'])]);
        $this->withToken($this->token())->getJson('/api/whatsapp/messages/'.self::MSG_DOC.'/media')->assertStatus(502);
        $this->assertSame([], $this->sent('10.0.0.5'));
    }

    public function test_with_chats_off_no_file_is_fetched(): void
    {
        config(['mailbox.connect.whatsapp' => false]);
        $this->withToken($this->token())->getJson('/api/whatsapp/messages/'.self::MSG_IN.'/media')->assertNotFound();
        $this->assertCount(0, Http::recorded());
    }

    public function test_opening_a_chat_clears_its_unread_count_in_connect(): void
    {
        Http::fake([self::CONNECT.'/conversations/'.self::CHAT_A.'/read' => Http::response(self::ok(['id' => self::CHAT_A, 'unreadCount' => 0]))]);
        $token = $this->token();

        $this->withToken($token)->postJson('/api/whatsapp/conversations/'.self::CHAT_A.'/read')->assertOk()->assertJsonPath('success', true);
        [$read] = $this->sent('/read');
        $this->assertSame(['POST', 'Bearer mk_test_portal'], [$read->method(), $read->header('Authorization')[0]]);

        $this->withToken($token)->postJson('/api/whatsapp/conversations/not-a-chat/read')->assertNotFound();
        $this->assertCount(1, $this->sent('/read'), 'an id that is not a UUID is not sent');
    }

    public function test_a_chat_that_cannot_be_marked_read_still_opens_without_an_error(): void
    {
        Http::fake([
            self::CONNECT.'/conversations/'.self::CHAT_A.'/read' => Http::response(['success' => false, 'error' => ['code' => 'NOT_FOUND', 'message' => 'Not found']], 404),
            self::CONNECT.'/conversations/'.self::CHAT_B.'/read' => Http::failedConnection(),
        ]);
        Log::spy();
        $token = $this->token();

        $this->withToken($token)->postJson('/api/whatsapp/conversations/'.self::CHAT_A.'/read')->assertOk();
        $this->withToken($token)->postJson('/api/whatsapp/conversations/'.self::CHAT_B.'/read')->assertOk();
        Log::shouldHaveReceived('info')->twice()->withArgs(fn ($message) => str_contains($message, 'could not be marked read'));
    }

    public function test_the_window_is_closed_a_day_after_the_last_message_in(): void
    {
        $old = now()->subHours(25)->utc()->format('Y-m-d\TH:i:s.v\Z');
        Http::fake([
            self::CONNECT.'/conversations?*' => Http::response(self::ok([self::chat(self::CHAT_A, 'Amina', '255700000011')])),
            self::CONNECT.'/conversations/'.self::CHAT_A.'/messages*' => Http::response(self::ok([self::message('m1', 'INBOUND', 'Habari', $old)])),
        ]);
        $this->withToken($this->token())->getJson('/api/whatsapp/conversations/'.self::CHAT_A)->assertOk()->assertJsonPath('data.session_window_open', false);
    }

    public function test_only_approved_templates_are_offered(): void
    {
        Http::fake([self::CONNECT.'/whatsapp/templates' => Http::response(self::ok([
            ['name' => 'portal_alert', 'language' => 'en', 'category' => 'UTILITY', 'status' => 'APPROVED', 'enabled' => true, 'variables' => ['event', 'details', 'link'], 'body' => 'Pastatrade101 portal: {{event}}.'],
            ['name' => 'follow_up', 'language' => 'sw', 'category' => 'MARKETING', 'status' => 'approved', 'variableCount' => 2],
            ['name' => 'old_offer', 'language' => 'en', 'category' => 'MARKETING', 'status' => 'APPROVED', 'enabled' => false],
            ['name' => 'waiting', 'language' => 'en', 'category' => 'UTILITY', 'status' => 'PENDING'],
        ]))]);

        $this->withToken($this->token())->getJson('/api/whatsapp/templates')->assertOk()->assertJsonPath('data', [
            ['internal_key' => 'portal_alert', 'meta_template_name' => 'portal_alert', 'label' => 'Portal alert', 'description' => 'Utility · en',
                'variables' => ['event', 'details', 'link'], 'body_text' => 'Pastatrade101 portal: {{event}}.', 'language' => 'en'],
            ['internal_key' => 'follow_up', 'meta_template_name' => 'follow_up', 'label' => 'Follow up', 'description' => 'Marketing · sw',
                'variables' => ['1', '2'], 'body_text' => null, 'language' => 'sw'],
        ]);
    }

    public function test_the_app_sends_text_or_an_approved_template(): void
    {
        Http::fake([
            self::CONNECT.'/whatsapp/templates' => Http::response(self::ok([
                ['name' => 'portal_alert', 'language' => 'en', 'category' => 'UTILITY', 'status' => 'APPROVED'],
                ['name' => 'waiting', 'language' => 'en', 'category' => 'UTILITY', 'status' => 'PENDING'],
            ])),
            self::CONNECT.'/whatsapp/messages' => Http::response(self::ok(['id' => 'msg-1', 'waMessageId' => 'wamid.TEST1'])),
        ]);
        Log::spy();
        $token = $this->token();

        $this->withToken($token)->postJson('/api/whatsapp/send', ['to' => '+255 700-000-011', 'body' => 'Karibu sana', 'idempotency_key' => 'app-key-0001'])
            ->assertOk()->assertJsonPath('data', ['wa_message_id' => 'wamid.TEST1', 'status' => 'sent']);
        $this->withToken($token)->postJson('/api/whatsapp/send', ['to' => '255700000011', 'template_name' => 'portal_alert', 'parameters' => ['one', 'two']])->assertOk();
        $this->withToken($token)->postJson('/api/whatsapp/send', ['to' => '255700000011', 'template_name' => 'waiting'])->assertStatus(422)
            ->assertJsonPath('errors.0.code', 'template_not_approved');
        $this->withToken($token)->postJson('/api/whatsapp/send', ['to' => '255700000011', 'body' => '   '])->assertStatus(422)
            ->assertJsonPath('errors.0.code', 'message_required');

        [$text, $template] = $this->sent('/whatsapp/messages');
        $this->assertSame(['to' => '+255700000011', 'content' => ['type' => 'text', 'text' => 'Karibu sana'], 'dispatch' => 'sync'], $text->data());
        $this->assertSame(['app-key-0001'], $text->header('Idempotency-Key'));
        $this->assertSame(['type' => 'template', 'templateName' => 'portal_alert', 'language' => 'en',
            'components' => [['type' => 'body', 'parameters' => [['type' => 'text', 'text' => 'one'], ['type' => 'text', 'text' => 'two']]]]], $template['content']);
        $this->assertNotEmpty($template->header('Idempotency-Key')[0], 'a key is made when the app sends none');
        // The send is logged, never its text.
        Log::shouldHaveReceived('info')->withArgs(fn ($message, $context = []) => $message === 'whatsapp: sent from the phone app' && ! str_contains(json_encode($context), 'Karibu'));
    }

    public function test_changes_to_chats_and_templates_are_done_in_connect(): void
    {
        $token = $this->token();
        $url = '/api/whatsapp/conversations/'.self::CHAT_A;
        foreach ([['patchJson', $url], ['putJson', $url], ['postJson', $url.'/notes'], ['getJson', '/api/whatsapp/templates/manage'],
            ['postJson', '/api/whatsapp/templates/check'], ['postJson', '/api/whatsapp/templates']] as [$method, $path]) {
            $this->withToken($token)->{$method}($path)->assertStatus(409)->assertJsonPath('errors.0.code', 'managed_by_makutano_connect');
        }
    }

    public function test_a_refused_key_never_signs_the_person_out_and_an_unreachable_connect_is_504(): void
    {
        Http::fake([
            self::CONNECT.'/whatsapp/connection' => Http::response(['success' => false, 'error' => ['code' => 'FORBIDDEN', 'message' => 'Missing scope whatsapp:read']], 403),
            self::CONNECT.'/conversations?*' => Http::failedConnection('cURL error 28: Operation timed out'),
        ]);
        $token = $this->token();

        $this->withToken($token)->getJson('/api/whatsapp/connection')->assertStatus(502)->assertJsonPath('errors.0.code', 'connect_refused')
            ->assertJsonPath('message', 'Makutano Connect refused this site\'s key: Missing scope whatsapp:read');
        $this->withToken($token)->getJson('/api/whatsapp/conversations')->assertStatus(504)->assertJsonPath('errors.0.code', 'connect_unreachable');
        $this->withToken($token)->getJson('/api/auth/me')->assertOk();

        config(['mailbox.connect.key' => null]);
        $this->withToken($token)->postJson('/api/whatsapp/send', ['to' => self::NUMBER, 'body' => 'Hi'])->assertStatus(409)->assertJsonPath('errors.0.code', 'not_linked');
    }

    // ── WhatsApp alerts ────────────────────────────────────────────────────

    public function test_numbers_become_international_and_odd_ones_are_dropped(): void
    {
        $this->assertSame(['255700000001', '255650000002', '255710000003', '255700000004'],
            WhatsAppAlerts::numbers('0700 000 001, +255 650 000 002, 710000003, 255700000004, 12345, 0700000001, 0220000001'));
        $this->assertCount(5, WhatsAppAlerts::numbers('0700000001,0700000002,0700000003,0700000004,0700000005,0700000006'));
    }

    public function test_variables_are_one_line_never_empty_and_capped(): void
    {
        $this->assertSame('a b  c   d', WhatsAppAlerts::oneLine("a\nb\t c     d"));
        $this->assertSame('—', WhatsAppAlerts::oneLine(" \n "));
        $long = WhatsAppAlerts::oneLine(str_repeat('x', 250));
        $this->assertSame(200, mb_strlen($long));
        $this->assertStringEndsWith('…', $long);
    }

    public function test_alerts_are_off_without_a_number_a_template_or_their_event(): void
    {
        Queue::fake();
        $alerts = app(WhatsAppAlerts::class);
        $quote = fn () => $alerts->quote(new QuoteRequest(['name' => 'Asha', 'email' => 'asha@shop.example', 'host' => 'example.com']));

        $this->alertsOn('', 'portal_alert');
        $quote();
        $this->alertsOn('0700000001', '');
        $quote();
        $this->alertsOn('not a number', 'portal_alert');
        $quote();
        $this->alertsOn();
        config(['mailbox.whatsapp_alerts.events' => 'check,mail']);
        $quote();
        Queue::assertNothingPushed();

        config(['mailbox.whatsapp_alerts.events' => 'quote']);
        $quote();
        Queue::assertPushed(SendWhatsAppAlert::class, 1);
    }

    public function test_a_new_check_is_sent_to_every_number(): void
    {
        Queue::fake();
        Http::fake([self::CONNECT.'/site-app/push' => Http::response(self::ok(['devices' => 1, 'sent' => 1, 'pruned' => 0]))]);
        User::factory()->create(['is_admin' => true]);
        $this->alertsOn('0700000001, 0700000002');
        $this->withoutDefer();
        $scan = Scan::create(['url' => 'https://example.com', 'host' => 'example.com', 'max_pages' => 100, 'intent' => 'new_site',
            'website_id' => '11111111-1111-1111-1111-111111111111', 'crawl_id' => '22222222-2222-2222-2222-222222222222', 'status' => 'running']);

        $log = app(CheckAlerts::class)->started($scan);

        $this->assertCount(1, $this->sent('/site-app/push'), 'the phone push still goes');
        $jobs = Queue::pushed(SendWhatsAppAlert::class);
        $this->assertSame(['255700000001', '255700000002'], $jobs->pluck('to')->all());
        $job = $jobs->first();
        $this->assertSame(['check', (string) $log->id, 'portal_alert', 'en', 'database', 'whatsapp'], [$job->event, $job->id, $job->template, $job->language, $job->connection, $job->queue]);
        $this->assertSame(['New SEO check: example.com', 'Planning a new website or a redesign · https://example.com', url('/admin/checks')], $job->fields);
    }

    public function test_new_mail_alerts_carry_the_sender_and_subject_never_the_text(): void
    {
        Queue::fake();
        $this->alertsOn();
        $account = (new MailAccount)->forceFill(['id' => 3, 'email_address' => 'info@pastatrade101.example.test']);
        $mail = fn (int $id, string $name, string $subject) => (new MailMessage)->forceFill(['id' => $id, 'mail_thread_id' => 40 + $id, 'from_name' => $name,
            'from_address' => 'sender'.$id.'@example.test', 'subject' => $subject, 'text_body' => 'The private text']);

        app(WhatsAppAlerts::class)->mail($account, [$mail(1, 'Amina', "Website\nquote"), $mail(2, '', '')]);

        $jobs = Queue::pushed(SendWhatsAppAlert::class)->values();
        $this->assertSame(['New email from Amina', 'Subject: Website quote', url('/admin/mail?thread=41')], $jobs[0]->fields);
        $this->assertSame(['New email from sender2@example.test', 'Subject: (no subject)', url('/admin/mail?thread=42')], $jobs[1]->fields);
        $this->assertSame(['1', '2'], [$jobs[0]->id, $jobs[1]->id]);
        $this->assertStringNotContainsString('private text', json_encode($jobs->pluck('fields')));

        // A burst becomes one alert.
        Queue::fake();
        app(WhatsAppAlerts::class)->mail($account, array_map(fn ($i) => $mail($i, 'N'.$i, 'S'.$i), range(1, 6)));
        $only = Queue::pushed(SendWhatsAppAlert::class)->sole();
        $this->assertSame(['6 new emails', 'To info@pastatrade101.example.test', url('/admin/mail')], $only->fields);
        $this->assertSame('batch-6', $only->id);
    }

    public function test_a_quote_request_is_sent(): void
    {
        Queue::fake();
        $this->alertsOn();
        config(['services.resend.key' => 're_test', 'seo.quote.from' => 'SEO Check <quotes@example.net>', 'seo.contact.email' => 'owner@example.net']);
        Http::fake(['api.resend.com/emails' => Http::response(['id' => 'em_1'])]);
        $scan = Scan::create(['url' => 'https://example.com', 'host' => 'example.com', 'max_pages' => 100, 'status' => 'done',
            'website_id' => '11111111-1111-1111-1111-111111111111', 'crawl_id' => '22222222-2222-2222-2222-222222222222']);

        $this->post(route('scans.quote', $scan), ['name' => 'Asha', 'email' => 'asha@shop.example', 'company_site' => ''])->assertSessionHas('quote_sent');

        $job = Queue::pushed(SendWhatsAppAlert::class)->sole();
        $this->assertSame(['New quote request from Asha', 'example.com · asha@shop.example', url('/admin/quotes')], $job->fields);
    }

    public function test_a_client_review_is_sent_once_when_it_first_arrives(): void
    {
        Queue::fake();
        $this->alertsOn();
        config(['services.resend.key' => 're_test', 'seo.quote.from' => 'SEO Check <quotes@example.net>', 'seo.contact.email' => 'owner@example.net']);
        Http::fake(['api.resend.com/emails' => Http::response(['id' => 'em_1'])]);
        $review = Review::create(['code' => Review::newCode(), 'client_name' => 'Neema Joseph', 'project' => 'goldfinch-adventures.com', 'status' => 'new']);
        $send = fn (int $rating) => $this->postJson('/api/reviews/invite/'.$review->code, ['name' => 'Neema J.', 'company' => 'Goldfinch', 'rating' => $rating,
            'text' => 'Fast, clear work, and the new site brings us bookings every single week.', 'language' => 'en', 'consent' => true])->assertOk();

        $send(5);
        $send(4);

        $job = Queue::pushed(SendWhatsAppAlert::class)->sole();
        $this->assertSame(['New client review from Neema J.', '★★★★★ · goldfinch-adventures.com', url('/admin/reviews')], $job->fields);
    }

    public function test_past_the_hourly_cap_alerts_are_skipped_and_logged_once(): void
    {
        Queue::fake();
        Log::spy();
        $this->alertsOn('0700000001,0700000002');
        config(['mailbox.whatsapp_alerts.max_per_hour' => 3]);
        $alerts = app(WhatsAppAlerts::class);
        foreach ([1, 2, 3] as $i) {
            $alerts->quote((new QuoteRequest(['name' => 'Asha', 'email' => 'a@shop.example', 'host' => 'example.com']))->forceFill(['id' => $i]));
        }

        Queue::assertPushed(SendWhatsAppAlert::class, 3);
        Log::shouldHaveReceived('warning')->once()->withArgs(fn ($message) => str_contains($message, 'hourly alert cap'));
    }

    // ── The send ───────────────────────────────────────────────────────────

    private function job(): SendWhatsAppAlert
    {
        return new SendWhatsAppAlert('check', '17', self::NUMBER, ['New SEO check: example.com', 'Improve my own website · https://example.com', 'https://seo.example.test/admin/checks'], 'portal_alert', 'en');
    }

    public function test_the_alert_goes_as_the_template_with_a_key_that_makes_a_retry_harmless(): void
    {
        Http::fake([self::CONNECT.'/whatsapp/messages' => Http::response(self::ok(['id' => 'msg-1', 'waMessageId' => 'wamid.ALERT']))]);
        $job = $this->job()->withFakeQueueInteractions();

        $job->handle(app(Connect::class));

        $job->assertNotFailed();
        [$request] = $this->sent('/whatsapp/messages');
        $this->assertSame(['seo-portal-wa-check-17-'.self::NUMBER], $request->header('Idempotency-Key'));
        $this->assertSame(['Bearer mk_test_portal'], $request->header('Authorization'));
        $this->assertSame(['to' => self::NUMBER, 'dispatch' => 'sync', 'content' => ['type' => 'template', 'templateName' => 'portal_alert', 'language' => 'en',
            'components' => [['type' => 'body', 'parameters' => [
                ['type' => 'text', 'text' => 'New SEO check: example.com'],
                ['type' => 'text', 'text' => 'Improve my own website · https://example.com'],
                ['type' => 'text', 'text' => 'https://seo.example.test/admin/checks'],
            ]]]]], $request->data());
        $this->assertSame([6, [60, 300, 900, 3600, 10800]], [$job->tries, $job->backoff()]);
    }

    public function test_a_refusal_that_trying_again_cannot_fix_ends_the_job(): void
    {
        Http::fake([self::CONNECT.'/whatsapp/messages' => Http::response(['success' => false, 'error' => ['code' => 'WHATSAPP_POLICY_BLOCKED',
            'message' => 'The recipient opted out.', 'details' => ['reason' => 'OPTED_OUT']]], 422)]);
        $job = $this->job()->withFakeQueueInteractions();

        $job->handle(app(Connect::class));

        $job->assertFailed();
    }

    public function test_a_failure_that_may_pass_is_tried_again(): void
    {
        Http::fake([self::CONNECT.'/whatsapp/messages' => Http::response(['success' => false, 'error' => ['code' => 'NO_MESSAGE_CREDITS', 'message' => 'No message credits left.']], 402)]);
        $job = $this->job()->withFakeQueueInteractions();

        $this->expectException(RuntimeException::class);
        $this->expectExceptionMessage('NO_MESSAGE_CREDITS');
        $job->handle(app(Connect::class));
    }

    public function test_which_failures_are_permanent(): void
    {
        $cases = [
            [422, 'VALIDATION_ERROR', '', 'to is not a phone number', true],
            [422, 'WHATSAPP_POLICY_BLOCKED', 'OPTED_OUT', 'opted out', true],
            [422, 'WHATSAPP_POLICY_BLOCKED', 'SERVICE_WINDOW_CLOSED', 'window closed', true],
            [502, 'META_API_ERROR', '', '(#132001) Template name does not exist in the translation', true],
            [422, 'WHATSAPP_POLICY_BLOCKED', 'TEMPLATE_NOT_APPROVED', 'Template not approved', false],
            [402, 'NO_MESSAGE_CREDITS', '', 'No credits', false],
            [502, 'META_API_ERROR', '', 'Service temporarily unavailable', false],
            [401, 'UNAUTHORIZED', '', 'Invalid key', false],
            [500, 'INTERNAL', '', 'x', false],
        ];
        foreach ($cases as [$status, $code, $reason, $message, $permanent]) {
            $this->assertSame($permanent, SendWhatsAppAlert::permanent($status, $code, $reason, $message), "$status $code $reason");
        }
    }
}
