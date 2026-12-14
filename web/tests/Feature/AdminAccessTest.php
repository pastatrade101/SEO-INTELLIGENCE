<?php

namespace Tests\Feature;

use App\Models\Scan;
use App\Models\User;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Http\Client\Request;
use Illuminate\Support\Facades\Http;
use Inertia\Testing\AssertableInertia as Assert;
use Tests\TestCase;

/**
 * /admin is private: admins sign in with their Supabase Auth account, and
 * only Supabase users granted admin here get past the sign-in.
 */
class AdminAccessTest extends TestCase
{
    use RefreshDatabase;

    private const UID = '9b2f4c1e-7d3a-4e8b-a6c5-2f1d0e9b8a71';

    protected function setUp(): void
    {
        parent::setUp();
        config(['services.supabase' => ['url' => 'https://supabase.test', 'key' => 'sb_publishable_test']]);
    }

    /** Supabase Auth answers a password sign-in for this user, or refuses it. */
    private function fakeSupabase(?string $uid = self::UID, int $status = 200): void
    {
        Http::preventStrayRequests();
        Http::fake([
            'supabase.test/auth/v1/token?grant_type=password' => $uid === null
                ? Http::response(['error_code' => 'invalid_credentials', 'msg' => 'Invalid login credentials'], $status === 200 ? 400 : $status)
                : Http::response([
                    'access_token' => 'supabase-access-token',
                    'user' => ['id' => $uid, 'email' => 'owner@example.com', 'user_metadata' => []],
                ]),
            'supabase.test/auth/v1/logout?scope=local' => Http::response(null, 204),
        ]);
    }

    private function scan(): Scan
    {
        return Scan::create([
            'url' => 'https://example.com', 'host' => 'example.com', 'max_pages' => 100,
            'website_id' => '00000000-0000-0000-0000-000000000001', 'crawl_id' => '00000000-0000-0000-0000-000000000002',
            'status' => 'done', 'finished_at' => now(),
        ]);
    }

    public function test_a_visitor_is_sent_to_the_sign_in_page_and_it_is_never_indexed(): void
    {
        $this->get('/admin')->assertRedirect(route('admin.login'));
        $this->get('/admin/settings')->assertRedirect(route('admin.login'));
        $this->getJson('/admin/checks')->assertNotFound();

        $this->get('/admin/login')
            ->assertOk()
            ->assertHeader('X-Robots-Tag', 'noindex, nofollow')
            ->assertInertia(fn (Assert $page) => $page->component('Admin/Login')->where('ready', true)->where('admin', null));
    }

    public function test_anyone_signed_in_without_admin_rights_gets_not_found(): void
    {
        $scan = $this->scan();
        $this->actingAs(User::factory()->create());

        $this->get('/admin')->assertNotFound();
        $this->get('/admin/checks')->assertNotFound();
        $this->put('/admin/settings', ['keep_hours' => 1])->assertNotFound();
        $this->delete(route('admin.checks.destroy', $scan))->assertNotFound();
        $this->post(route('admin.checks.stop', $scan))->assertNotFound();
        $this->assertModelExists($scan);
    }

    public function test_a_visitor_cannot_delete_or_stop_a_check(): void
    {
        $scan = $this->scan();

        $this->delete(route('admin.checks.destroy', $scan))->assertRedirect(route('admin.login'));
        $this->post(route('admin.checks.stop', $scan))->assertRedirect(route('admin.login'));
        $this->assertModelExists($scan);
    }

    public function test_the_granted_supabase_user_signs_in_and_out(): void
    {
        $this->fakeSupabase();
        $admin = User::factory()->admin()->create(['supabase_id' => self::UID, 'email' => 'old@example.com']);

        $this->get('/admin/checks');
        $this->post('/admin/login', ['email' => 'owner@example.com', 'password' => 'correct horse'])
            ->assertRedirect('/admin/checks');
        $this->assertAuthenticatedAs($admin);
        $this->assertSame('owner@example.com', $admin->fresh()->email);
        // The Supabase session is closed again; the admin uses Laravel's.
        Http::assertSent(fn (Request $r) => str_ends_with($r->url(), '/auth/v1/logout?scope=local')
            && $r->hasHeader('Authorization', 'Bearer supabase-access-token'));
        $this->get('/admin')->assertOk()->assertInertia(fn (Assert $page) => $page
            ->component('Admin/Dashboard')
            ->where('admin.email', 'owner@example.com'));

        $this->post('/admin/logout')->assertRedirect(route('admin.login'));
        $this->assertGuest();
    }

    public function test_a_supabase_user_who_is_not_an_admin_is_refused(): void
    {
        $this->fakeSupabase('11111111-2222-3333-4444-555555555555');
        User::factory()->admin()->create(['supabase_id' => self::UID]);

        $this->from('/admin/login')->post('/admin/login', ['email' => 'someone@example.com', 'password' => 'their password'])
            ->assertRedirect('/admin/login')
            ->assertSessionHasErrors(['email' => 'These details do not match an admin account.']);
        $this->assertGuest();
    }

    public function test_a_wrong_password_is_refused_and_tries_are_limited(): void
    {
        $this->fakeSupabase(null);
        User::factory()->admin()->create(['supabase_id' => self::UID]);

        for ($i = 0; $i < 5; $i++) {
            $this->post('/admin/login', ['email' => 'owner@example.com', 'password' => 'wrong'])
                ->assertSessionHasErrors(['email' => 'These details do not match an admin account.']);
        }
        $this->post('/admin/login', ['email' => 'owner@example.com', 'password' => 'wrong'])
            ->assertSessionHasErrors('email');
        $this->assertStringStartsWith('Too many tries.', session('errors')->first('email'));
        Http::assertSentCount(5);
        $this->assertGuest();
    }

    public function test_sign_in_says_so_when_supabase_is_not_set_up(): void
    {
        config(['services.supabase' => ['url' => null, 'key' => null]]);
        Http::fake();

        $this->post('/admin/login', ['email' => 'owner@example.com', 'password' => 'x'])
            ->assertSessionHasErrors(['email' => 'Admin sign-in is not set up: set SUPABASE_URL and SUPABASE_PUBLISHABLE_KEY in .env.']);
        Http::assertNothingSent();
    }

    public function test_admin_grant_marks_a_supabase_user_as_admin_and_revoke_takes_it_away(): void
    {
        $this->artisan('admin:grant', ['uid' => 'not-a-uid'])->assertExitCode(1);

        $this->artisan('admin:grant', ['uid' => strtoupper(self::UID)])
            ->expectsQuestion('E-mail address (as in Supabase)', 'Owner@Example.com')
            ->expectsOutputToContain('owner@example.com can now sign in')
            ->assertExitCode(0);
        $admin = User::sole();
        $this->assertSame([self::UID, 'owner@example.com', true], [$admin->supabase_id, $admin->email, $admin->is_admin]);
        $this->assertNull($admin->password);

        $this->actingAs($admin)->get('/admin')->assertOk();
        $this->artisan('admin:grant', ['uid' => self::UID, '--revoke' => true])->assertExitCode(0);
        // The next request loads the user again, without admin rights.
        $this->actingAs($admin->fresh())->get('/admin')->assertNotFound();
    }
}
