<?php

namespace Tests\Feature;

use App\Models\Review;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Tests\TestCase;

/**
 * Client reviews: the admin makes a link per client, the client sends their
 * review through it, and it shows on pastatrade101.com only once published.
 */
class ReviewsTest extends TestCase
{
    use RefreshDatabase;

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'services.resend.key' => 're_test',
            'seo.quote.from' => 'SEO Check <quotes@example.net>',
            'seo.contact.email' => 'owner@example.net',
            'seo.reviews.link_base' => 'https://portfolio.example.test/review/',
        ]);
        Http::preventStrayRequests();
        Http::fake(['api.resend.com/emails' => Http::response(['id' => 'em_1'])]);
    }

    private function link(array $fields = []): Review
    {
        $this->actingAs(User::factory()->admin()->create());
        $this->post(route('admin.reviews.store'), $fields + [
            'client_name' => 'Neema Joseph', 'client_company' => 'Goldfinch Adventures',
            'project' => 'goldfinch-adventures.com', 'email' => 'neema@client.example.test', 'note' => 'Paid in full',
        ])->assertRedirect()->assertSessionHas('review_created');
        auth()->logout();

        return Review::sole();
    }

    private function review(array $over = []): array
    {
        return $over + ['name' => 'Neema J.', 'company' => 'Goldfinch Adventures', 'rating' => 5,
            'text' => "Fast, clear work, and the new site brings us bookings every week.\nAsante!", 'language' => 'en', 'consent' => true];
    }

    /** @return list<Request> */
    private function mails(): array
    {
        return collect(Http::recorded())->map(fn ($r) => $r[0])->filter(fn (Request $r) => str_contains($r->url(), 'resend.com'))->values()->all();
    }

    public function test_only_admins_reach_reviews(): void
    {
        $this->get(route('admin.reviews.index'))->assertRedirect(route('admin.login'));
        $this->actingAs(User::factory()->create())->get(route('admin.reviews.index'))->assertNotFound();
    }

    public function test_the_admin_makes_a_link_with_a_code_of_its_own(): void
    {
        $review = $this->link();

        $this->assertMatchesRegularExpression('/^[A-HJKMNP-Z2-9]{8}$/', $review->code);
        $this->assertSame(['new', 'https://portfolio.example.test/review/'.$review->code], [$review->status, $review->link()]);

        $this->actingAs(User::factory()->admin()->create())->get(route('admin.reviews.index'))->assertOk()
            ->assertInertia(fn ($page) => $page->component('Admin/Reviews')
                ->where('reviews.0.link', 'https://portfolio.example.test/review/'.$review->code)
                ->where('reviews.0.email', 'neema@client.example.test')
                ->where('reviews.0.initials', 'NJ')
                ->where('site', 'https://portfolio.example.test')
                ->where('admin.reviews_waiting', 0));
        $this->post(route('admin.reviews.store'), ['client_name' => ''])->assertSessionHasErrors('client_name');
    }

    public function test_the_client_page_shows_who_it_is_for_and_never_the_private_fields(): void
    {
        $review = $this->link();

        $res = $this->getJson('/api/reviews/invite/'.strtolower($review->code))->assertOk()
            ->assertJsonPath('data.for', 'Neema Joseph')
            ->assertJsonPath('data.company', 'Goldfinch Adventures')
            ->assertJsonPath('data.project', 'goldfinch-adventures.com')
            ->assertJsonPath('data.state', 'open')
            ->assertJsonPath('data.review', null);
        $this->assertStringNotContainsString('neema@client', $res->getContent());
        $this->assertStringNotContainsString('Paid in full', $res->getContent());
        $this->assertSame('opened', $review->fresh()->status);

        $this->getJson('/api/reviews/invite/ZZZZZZZZ')->assertStatus(404);
        $this->getJson('/api/reviews/invite/not-a-code!')->assertStatus(404);
    }

    public function test_the_client_sends_a_review_and_the_owner_is_told(): void
    {
        $review = $this->link();
        $url = '/api/reviews/invite/'.$review->code;

        $this->postJson($url, $this->review(['rating' => 0, 'consent' => false, 'text' => 'short']))->assertStatus(422)
            ->assertJsonFragment(['field' => 'rating'])->assertJsonFragment(['field' => 'consent'])->assertJsonFragment(['field' => 'text']);
        $this->postJson($url, $this->review())->assertOk()->assertJsonPath('data.state', 'submitted')
            ->assertJsonPath('data.review.rating', 5);

        $review->refresh();
        $this->assertSame(['submitted', 'Neema J.', 5, "Fast, clear work, and the new site brings us bookings every week.\nAsante!", 'en', true],
            [$review->status, $review->name, $review->rating, $review->body, $review->language, $review->consent]);
        $this->postJson($url, $this->review(['text' => str_repeat('Kazi nzuri. ', 30)]))->assertStatus(422)->assertJsonFragment(['field' => 'text']);
        [$mail] = $this->mails();
        $this->assertSame(['owner@example.net'], $mail['to']);
        $this->assertSame('New review: Neema J. ★★★★★', $mail['subject']);
        $this->assertStringContainsString(route('admin.reviews.index'), $mail['text']);

        // Until it is published the client can still change it.
        $this->postJson($url, $this->review(['rating' => 4, 'language' => 'sw', 'text' => 'Kazi nzuri sana. Tovuti mpya inaleta wateja kutoka nje kila wiki.']))->assertOk();
        $this->assertSame('Review changed: Neema J. ★★★★☆', $this->mails()[1]['subject']);
        $this->assertSame(['sw', 4], [$review->fresh()->language, $review->fresh()->rating]);
        $this->getJson($url)->assertJsonPath('data.state', 'submitted')->assertJsonPath('data.review.language', 'sw');
    }

    public function test_a_bot_that_fills_the_hidden_field_changes_nothing(): void
    {
        $review = $this->link();

        $this->postJson('/api/reviews/invite/'.$review->code, $this->review(['website' => 'https://spam.example']))->assertOk();
        $this->assertNull($review->fresh()->rating);
        $this->assertSame([], $this->mails());
    }

    public function test_only_published_reviews_reach_the_portfolio(): void
    {
        $review = $this->link();
        $other = Review::create(['code' => Review::newCode(), 'client_name' => 'Juma', 'status' => 'published', 'name' => 'Juma K.',
            'rating' => 4, 'body' => 'Good work on our hotel site.', 'language' => 'en', 'consent' => true, 'published_at' => now()->subDay()]);
        $this->postJson('/api/reviews/invite/'.$review->code, $this->review())->assertOk();

        $this->getJson('/api/reviews')->assertOk()->assertJsonPath('data.count', 1)->assertJsonPath('data.items.0.name', 'Juma K.');

        $admin = User::factory()->admin()->create();
        $this->actingAs($admin)->get(route('admin.reviews.index'))->assertInertia(fn ($page) => $page->where('admin.reviews_waiting', 1));
        $this->patch(route('admin.reviews.update', $review), ['action' => 'publish'])->assertRedirect();
        auth()->logout();

        $res = $this->getJson('/api/reviews')->assertOk()
            ->assertJsonPath('data.count', 2)->assertJsonPath('data.average', 4.5)
            ->assertJsonPath('data.items.0.name', 'Neema J.')
            ->assertJsonPath('data.items.0.initials', 'NJ')
            ->assertJsonPath('data.items.0.company', 'Goldfinch Adventures')
            ->assertJsonPath('data.items.1.id', $other->id);
        $this->assertStringContainsString('max-age=300', $res->headers->get('Cache-Control'));
        $this->assertStringNotContainsString('neema@client', $res->getContent());
        $this->assertArrayNotHasKey('code', $res->json('data.items.0'));

        // Published: the link thanks them and takes no changes.
        $this->getJson('/api/reviews/invite/'.$review->code)->assertJsonPath('data.state', 'closed');
        $this->postJson('/api/reviews/invite/'.$review->code, $this->review(['rating' => 1]))->assertStatus(409);

        $this->actingAs($admin)->patch(route('admin.reviews.update', $review), ['action' => 'hide']);
        auth()->logout();
        $this->getJson('/api/reviews')->assertJsonPath('data.count', 1);
    }

    public function test_the_admin_edits_publishes_only_sent_reviews_and_deletes(): void
    {
        $review = $this->link();
        $this->actingAs(User::factory()->admin()->create());

        $this->patch(route('admin.reviews.update', $review), ['action' => 'publish'])
            ->assertSessionHasErrors(['review' => 'Neema Joseph has not sent a review yet.']);
        $this->assertSame('new', $review->fresh()->status);

        $review->update(['name' => 'Neema Jo', 'rating' => 5, 'body' => 'Great work.', 'status' => 'submitted', 'consent' => true]);
        $this->patch(route('admin.reviews.update', $review), ['action' => 'edit', 'client_name' => 'Neema Joseph', 'name' => 'Neema J.', 'company' => 'Goldfinch', 'language' => 'sw'])
            ->assertSessionHasNoErrors();
        $this->assertSame(['Neema J.', 'Goldfinch', 'sw'], [$review->fresh()->name, $review->fresh()->company, $review->fresh()->language]);
        // A link with no review yet keeps the review's fields empty.
        $other = Review::create(['code' => Review::newCode(), 'client_name' => 'Juma', 'status' => 'new']);
        $this->patch(route('admin.reviews.update', $other), ['action' => 'edit', 'client_name' => 'Juma K.', 'name' => 'Juma Kassim', 'language' => 'sw'])->assertSessionHasNoErrors();
        $this->assertSame(['Juma K.', null, null], [$other->fresh()->client_name, $other->fresh()->name, $other->fresh()->language]);

        $this->delete(route('admin.reviews.destroy', $review))->assertRedirect();
        $this->assertSame(1, Review::count());
        auth()->logout();
        $this->getJson('/api/reviews/invite/'.$review->code)->assertStatus(404);
    }
}
