<?php

namespace Tests\Feature;

use App\Models\QuoteRequest;
use App\Models\Scan;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Facades\Artisan;
use Illuminate\Support\Facades\DB;
use Tests\TestCase;

/** The one-off move of the old SQLite data into the app's database (Postgres on Supabase). */
class ImportSqliteTest extends TestCase
{
    use RefreshDatabase;

    private string $file;

    protected function setUp(): void
    {
        parent::setUp();
        $this->file = tempnam(sys_get_temp_dir(), 'old-web').'.sqlite';
        touch($this->file);
        config(['database.connections.old_fixture' => ['driver' => 'sqlite', 'database' => $this->file, 'prefix' => '', 'foreign_key_constraints' => true]]);
        Artisan::call('migrate', ['--database' => 'old_fixture', '--force' => true]);
        $old = DB::connection('old_fixture');
        $old->table('scans')->insert([
            'id' => '01kcejd0000000000000000000', 'url' => 'https://example.com', 'host' => 'example.com', 'max_pages' => 100,
            'website_id' => '00000000-0000-0000-0000-000000000001', 'crawl_id' => '00000000-0000-0000-0000-000000000002',
            'status' => 'done', 'created_at' => '2026-12-13 10:00:00', 'updated_at' => '2026-12-13 10:05:00',
        ]);
        $old->table('quote_requests')->insert([
            'id' => 7, 'scan_id' => '01kcejd0000000000000000000', 'host' => 'example.com', 'name' => 'Asha', 'email' => 'asha@example.com',
            'issues' => json_encode([['rule_id' => 'r1', 'title' => 'Missing titles', 'affected' => 4]]), 'delivery' => 'sent',
            'created_at' => '2026-12-13 11:00:00', 'updated_at' => '2026-12-13 11:00:00',
        ]);
        DB::purge('old_fixture');
    }

    protected function tearDown(): void
    {
        @unlink($this->file);
        parent::tearDown();
    }

    public function test_checks_and_quote_requests_are_copied_with_their_ids(): void
    {
        $this->artisan('seo:import-sqlite', ['path' => $this->file])
            ->expectsOutputToContain('Copied 0 users, 1 scans, 1 quote_requests, 0 settings, 0 daily_check_counts.')
            ->assertExitCode(0);

        $quote = QuoteRequest::sole();
        $this->assertSame([7, 'Missing titles', '01kcejd0000000000000000000'], [$quote->id, $quote->issues[0]['title'], $quote->scan_id]);
        $this->assertSame('example.com', Scan::sole()->host);
        // New requests get ids after the copied ones.
        $this->assertSame(8, QuoteRequest::create(['host' => 'x.example', 'name' => 'Juma', 'email' => 'j@example.com', 'issues' => []])->id);
    }

    public function test_it_refuses_to_copy_twice(): void
    {
        $this->artisan('seo:import-sqlite', ['path' => $this->file])->assertExitCode(0);

        $this->artisan('seo:import-sqlite', ['path' => $this->file])
            ->expectsOutputToContain('The scans table here already has rows. Nothing was copied.')
            ->assertExitCode(1);
        $this->assertSame(1, Scan::count());
    }
}
