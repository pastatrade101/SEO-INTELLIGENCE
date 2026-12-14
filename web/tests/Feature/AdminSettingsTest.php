<?php

namespace Tests\Feature;

use App\Models\Scan;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Str;
use Illuminate\Testing\TestResponse;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/** Settings saved in /admin/settings replace the .env values the public check uses. */
class AdminSettingsTest extends TestCase
{
    use RefreshDatabase;

    protected function setUp(): void
    {
        parent::setUp();
        config([
            'seo.api_url' => 'http://engine.test',
            'seo.email' => 'svc@example.com',
            'seo.password' => 'secret',
            'seo.org_id' => 'org-1',
            'seo.page_limits' => [500, 100, 2000, 5000],
            'seo.keep_hours' => 24,
        ]);
    }

    /** @param  array<string, mixed>  $values */
    private function save(array $values = []): TestResponse
    {
        return $this->actingAs(User::factory()->admin()->create())->put('/admin/settings', $values + [
            'default_page_limit' => 500,
            'max_page_limit' => 5000,
            'keep_hours' => 24,
            'checks_paused' => false,
            'pause_message' => '',
        ]);
    }

    private function scan(string $status = 'done'): Scan
    {
        return Scan::create([
            'url' => 'https://example.com', 'host' => 'example.com', 'max_pages' => 100,
            'website_id' => (string) Str::uuid(), 'crawl_id' => (string) Str::uuid(),
            'status' => $status, 'finished_at' => $status === 'running' ? null : now(),
        ]);
    }

    public function test_without_saved_settings_the_env_values_are_used(): void
    {
        $this->get('/')->assertInertia(fn (Assert $page) => $page
            ->where('limits', [500, 100, 2000, 5000])
            ->where('paused', null)
            ->where('app.keep_hours', 24));
    }

    public function test_saved_page_limits_shape_the_form_and_are_enforced(): void
    {
        Http::preventStrayRequests();
        $this->save(['default_page_limit' => 100, 'max_page_limit' => 1000])
            ->assertSessionHas('notice', 'Settings saved.');

        $this->get('/')->assertInertia(fn (Assert $page) => $page->where('limits', [100, 500, 1000]));
        // A limit above the maximum is refused before the engine is asked.
        $this->post('/scans', ['url' => 'example.com', 'max_pages' => 2000])->assertSessionHasErrors('max_pages');
        Http::assertNothingSent();
    }

    public function test_the_default_cannot_be_bigger_than_the_maximum(): void
    {
        $this->save(['default_page_limit' => 2000, 'max_page_limit' => 1000])
            ->assertSessionHasErrors(['default_page_limit' => 'The default page limit cannot be bigger than the maximum.']);
        $this->assertDatabaseCount('settings', 0);
    }

    public function test_the_saved_keep_time_is_shown_and_used_by_prune(): void
    {
        Http::fake([
            'engine.test/api/v1/auth/login' => Http::response(['token' => 't']),
            'engine.test/api/v1/orgs/org-1/websites/*' => Http::response(null, 204),
        ]);
        $this->freezeSecond();
        $this->save(['keep_hours' => 2]);
        $old = $this->scan();

        $this->get('/')->assertInertia(fn (Assert $page) => $page->where('app.keep_hours', 2));
        $this->assertTrue($old->keptUntil()->equalTo(now()->addHours(2)));

        $this->travel(3)->hours();
        $fresh = $this->scan();
        $this->artisan('seo:prune')->expectsOutputToContain('Deleted 1 checks of 1 sites')->assertExitCode(0);
        $this->assertModelMissing($old);
        $this->assertModelExists($fresh);
    }

    public function test_a_keep_time_of_zero_turns_deletion_off(): void
    {
        Http::fake();
        $this->save(['keep_hours' => 0]);
        $scan = $this->scan();
        $this->travel(100)->hours();

        $this->artisan('seo:prune')->expectsOutputToContain('Deletion is off')->assertExitCode(0);
        $this->assertModelExists($scan);
        Http::assertNothingSent();
    }

    public function test_paused_checks_show_the_message_and_refuse_new_checks(): void
    {
        Http::preventStrayRequests();
        $this->save(['checks_paused' => true, 'pause_message' => 'Back at 14:00.']);
        $done = $this->scan();

        $this->get('/')->assertInertia(fn (Assert $page) => $page->where('paused', 'Back at 14:00.'));
        $this->from('/')->post('/scans', ['url' => 'example.com'])
            ->assertRedirect('/')
            ->assertSessionHasErrors(['url' => 'Back at 14:00.']);
        $this->post(route('scans.again', $done))->assertSessionHasErrors(['again' => 'Back at 14:00.']);
        $this->assertDatabaseCount('scans', 1);
        Http::assertNothingSent();
    }

    public function test_pausing_without_a_message_uses_the_default_one(): void
    {
        $this->save(['checks_paused' => true]);

        $this->get('/')->assertInertia(fn (Assert $page) => $page
            ->where('paused', 'New checks are paused for a short while. Please try again later.'));
    }

    public function test_the_settings_page_shows_saved_values_and_their_env_fallbacks(): void
    {
        $this->save(['keep_hours' => 6]);

        $this->get('/admin/settings')->assertInertia(fn (Assert $page) => $page
            ->component('Admin/Settings')
            ->where('values.keep_hours', 6)
            ->where('fallback.keep_hours', 24)
            ->where('values.default_page_limit', 500)
            ->where('offered', [500, 100, 2000, 5000]));
    }
}
