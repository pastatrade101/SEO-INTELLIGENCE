<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

// Maintenance clients (Client Site Monitor): who a site belongs to and who
// gets its monthly report. engine_* ids point at the client and project in
// the engine's maintenance organization.
return new class extends Migration
{
    public function up(): void
    {
        Schema::create('clients', function (Blueprint $table) {
            $table->id();
            $table->string('name', 160);
            $table->string('contact_name', 160)->nullable();
            $table->string('contact_email', 254)->nullable();
            $table->string('contact_phone', 40)->nullable();
            $table->json('report_emails')->nullable();
            $table->string('report_language', 5)->default('en');
            $table->text('notes')->nullable();
            $table->uuid('engine_client_id')->nullable()->unique();
            $table->uuid('engine_project_id')->nullable()->unique();
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('clients');
    }
};
