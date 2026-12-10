FROM --platform=$BUILDPLATFORM mcr.microsoft.com/dotnet/sdk:11.0.101@sha256:6a14ece77c00a311b43289dd63ba7ae5aec70242374648fb9c32e629a1434f7d AS build
WORKDIR /source
COPY --link Directory.Build.props Directory.Packages.props NuGet.Config ./
COPY --link src/Kodosi.Host/Kodosi.Host.csproj src/Kodosi.Host/packages.lock.json src/Kodosi.Host/
RUN dotnet restore src/Kodosi.Host/Kodosi.Host.csproj --locked-mode
COPY --link src/Kodosi.Host/ src/Kodosi.Host/
RUN dotnet publish src/Kodosi.Host/Kodosi.Host.csproj --configuration Release --no-restore --output /app/publish /p:UseAppHost=false

FROM mcr.microsoft.com/dotnet/aspnet:11.0.1@sha256:ec42ae2b180bd5ac1bb71d9aa746edacde13428a75ebc4d859917742a63edc30 AS runtime
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends curl && rm -rf /var/lib/apt/lists/*
COPY --link --from=build /app/publish/ ./
USER $APP_UID
EXPOSE 8080 3478/udp
ENTRYPOINT ["dotnet", "Kodosi.Host.dll"]
