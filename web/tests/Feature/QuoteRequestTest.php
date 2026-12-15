<?php

namespace Tests\Feature;

use App\Models\QuoteRequest;
use App\Models\Scan;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

class QuoteRequestTest extends TestCase
{
    use RefreshDatabase;

    private function scan(): Scan
    {
        return Scan::create([
            'url' => 'https://example.com', 'host' => 'example.com', 'max_pages' => 100,
            'website_id' => '11111111-1111-1111-1111-111111111111',
            'crawl_id' => '22222222-2222-2222-2222-222222222222', 'status' => 'done',
        ]);
    }

    private function configure(): void
    {
        config([
            'services.resend.key' => 're_test',
            'seo.quote.from' => 'SEO Check <quotes@example.net>',
            'seo.quote.send_copy' => true,
            'seo.contact.email' => 'owner@example.net',
            'seo.contact.name' => 'Pastory',
        ]);
    }

    private function payload(array $over = []): array
    {
        return array_merge([
            'name' => 'Asha',
            'email' => 'asha@shop.example',
            'phone' => '+255 712 345 678',
            'message' => 'Please call me.',
            'issues' => [['rule_id' => 'links.broken_internal', 'title' => 'Internal link points to a missing page', 'affected' => 4]],
            'context' => ['verdict' => 'Needs work', 'serious_pages' => 6, 'pages_checked' => 40],
            'company_site' => '',
        ], $over);
    }

    public function test_a_request_is_saved_and_emailed_to_the_owner_through_resend(): void
    {
        $this->configure();
        Http::fake(['api.resend.com/*' => Http::response(['id' => 'e1'])]);
        $scan = $this->scan();

        $this->from(route('scans.results', $scan))
            ->post(route('scans.quote', $scan), $this->payload())
            ->assertRedirect(route('scans.results', $scan))
            ->assertSessionHas('quote_sent', ['name' => 'Asha', 'email' => 'asha@shop.example']);

        $q = QuoteRequest::sole();
        $this->assertSame('sent', $q->delivery);
        $this->assertSame('example.com', $q->host);
        $this->assertSame(4, $q->issues[0]['affected']);

        Http::assertSentCount(2);
        Http::assertSent(fn (Request $r) => $r->url() === 'https://api.resend.com/emails'
            && $r->hasHeader('Authorization', 'Bearer re_test')
            && $r['to'] === ['owner@example.net']
            && $r['reply_to'] === 'asha@shop.example'
            && str_contains($r['text'], 'Internal link points to a missing page (4 pages)')
            && str_contains($r['text'], 'Pages with a serious problem: 6 of 40')
            && str_contains($r['text'], route('scans.results', $scan)));
        Http::assertSent(fn (Request $r) => $r['to'] === ['asha@shop.example'] && $r['reply_to'] === 'owner@example.net');
    }

    public function test_crawled_text_is_escaped_in_the_html_email(): void
    {
        $this->configure();
        config(['seo.quote.send_copy' => false]);
        Http::fake(['api.resend.com/*' => Http::response(['id' => 'e1'])]);
        $scan = $this->scan();

        $this->post(route('scans.quote', $scan), $this->payload(['name' => '<script>x</script>']));

        Http::assertSent(fn (Request $r) => ! str_contains($r['html'], '<script>') && str_contains($r['html'], '&lt;script&gt;'));
    }

    public function test_both_emails_are_branded_and_link_the_report_until_it_is_deleted(): void
    {
        $this->configure();
        config(['seo.keep_hours' => 24, 'seo.report.timezone' => 'Africa/Dar_es_Salaam', 'seo.report.brand_name' => 'Pastory Joseph']);
        Http::fake(['api.resend.com/*' => Http::response(['id' => 'e1'])]);
        $scan = $this->scan();
        $scan->update(['finished_at' => '2026-12-13 09:30:00']);

        $this->post(route('scans.quote', $scan), $this->payload());

        $report = route('scans.results', $scan);
        $pdf = route('scans.download', [$scan, 'pdf']);
        Http::assertSent(fn (Request $r) => $r['to'] === ['owner@example.net']
            && $r['subject'] === 'New quote request: example.com (Asha)'
            && str_contains($r['html'], asset('brand/email-logo.png'))
            && str_contains($r['html'], 'alt="Pastory Joseph"')
            && str_contains($r['html'], 'Asha wants help with example.com')
            && str_contains($r['html'], 'href="mailto:asha@shop.example?subject=Your%20quote%20for%20example.com"')
            && str_contains($r['html'], 'href="https://wa.me/255712345678"')
            && str_contains($r['html'], 'Internal link points to a missing page')
            && str_contains($r['html'], 'href="'.$report.'"')
            && str_contains($r['html'], 'The report link works until 14 Dec 2026, 12:30 EAT.')
            && str_contains($r['html'], 'href="'.$pdf.'"')
            && str_contains($r['text'], 'The report link works until 14 Dec 2026, 12:30 EAT.'));
        Http::assertSent(fn (Request $r) => $r['to'] === ['asha@shop.example']
            && $r['subject'] === 'Your quote request for example.com'
            && str_contains($r['html'], asset('brand/email-logo.png'))
            && str_contains($r['html'], 'Thanks, Asha. Your request is in.')
            && str_contains($r['html'], 'Pastory will look at your report for')
            && str_contains($r['html'], 'Kept until 14 Dec 2026, 12:30 EAT')
            && str_contains($r['html'], 'href="'.$pdf.'"')
            && ! str_contains($r['html'], 'Please call me.')
            && str_contains($r['text'], 'Hi Asha,'));
    }

    public function test_the_note_keeps_its_line_breaks_and_stays_escaped(): void
    {
        $this->configure();
        config(['seo.quote.send_copy' => false]);
        Http::fake(['api.resend.com/*' => Http::response(['id' => 'e1'])]);

        $this->post(route('scans.quote', $this->scan()), $this->payload(['message' => "<b>Hi</b>\nSecond line", 'phone' => '0712 345 678']));

        Http::assertSent(fn (Request $r) => str_contains($r['html'], '&lt;b&gt;Hi&lt;/b&gt;<br />')
            && ! str_contains($r['html'], '<b>Hi</b>')
            // A local number cannot open WhatsApp, so only the phone link is offered.
            && ! str_contains($r['html'], 'wa.me')
            && str_contains($r['html'], 'href="tel:0712345678"'));
    }

    public function test_without_resend_settings_the_request_is_still_saved(): void
    {
        Http::fake();
        $scan = $this->scan();

        $this->post(route('scans.quote', $scan), $this->payload())->assertSessionHas('quote_sent');

        $this->assertSame('not_configured', QuoteRequest::sole()->delivery);
        Http::assertNothingSent();
    }

    public function test_a_resend_error_keeps_the_request_and_records_why(): void
    {
        $this->configure();
        Http::fake(['api.resend.com/*' => Http::response(['message' => 'domain not verified'], 403)]);
        $scan = $this->scan();

        $this->post(route('scans.quote', $scan), $this->payload())->assertSessionHas('quote_sent');

        $q = QuoteRequest::sole();
        $this->assertSame('failed', $q->delivery);
        $this->assertStringContainsString('domain not verified', $q->delivery_error);
    }

    public function test_name_and_email_are_required_and_bots_are_refused(): void
    {
        Http::fake();
        $scan = $this->scan();

        $this->post(route('scans.quote', $scan), $this->payload(['name' => '', 'email' => 'nope']))
            ->assertSessionHasErrors(['name', 'email']);
        $this->post(route('scans.quote', $scan), $this->payload(['company_site' => 'http://spam.example']))
            ->assertSessionHasErrors('company_site');

        $this->post(route('scans.quote', $scan), $this->payload(['company_site' => 'cheap pills www.spam.example']))
            ->assertSessionHasErrors('company_site');

        $this->assertSame(0, QuoteRequest::count());
    }

    public function test_an_autofilled_company_name_in_the_hidden_field_still_reaches_the_owner(): void
    {
        $this->configure();
        Http::fake(['api.resend.com/*' => Http::response(['id' => 'abc'])]);
        $scan = $this->scan();

        $this->post(route('scans.quote', $scan), $this->payload(['company_site' => 'Pastatrade101 Ltd']))
            ->assertSessionHasNoErrors();

        $this->assertSame(1, QuoteRequest::count());
        $this->assertSame('sent', QuoteRequest::first()->delivery);
    }

    public function test_pages_receive_a_cleaned_contact(): void
    {
        config(['seo.contact' => ['name' => 'Pastory', 'email' => 'not-an-email', 'whatsapp' => '+255 712-345 678']]);

        $this->get('/')->assertInertia(fn (Assert $page) => $page
            ->where('contact.whatsapp', '255712345678')
            ->where('contact.email', null)
            ->where('contact.name', 'Pastory')
            ->where('quote.email_ready', false));
    }
}
